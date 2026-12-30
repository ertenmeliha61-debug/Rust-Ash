//! Embedded resources as types (`Ash.EmbeddableType`).
//!
//! Casting input runs the primary create action of the resource, or the update action when there
//! already is a value. Setting the value to `nil` runs the destroy action. In arrays, items are
//! matched with existing ones by their primary key, if it is public.

use super::composite::{self, prepend_path};
use super::{
    Atomic, ConstraintKind, ConstraintSpec, MergeLoadContext, Rewrite, StorageStability,
    StorageType, Type, TypeLoadContext, TypeRef, TypeResult, api, registry,
};
use crate::actions::helpers::{ActionSubject, maybe_embedded_domain, visibility_fields};
use crate::actions::read::calculations;
use crate::error::{AshError, ErrorDetail, ErrorKind, Result, TypeError};
use crate::expr::Expr;
use crate::generator::Gen;
use crate::gettext::error_message;
use crate::load::{LoadStatement, LoadedOpts};
use crate::query::QueryCalculation;
use crate::resource::info::{UniqueKey, UniqueKeyType};
use crate::resource::{Accept, Action, ActionType, Attribute, BulkStrategy, DefaultValue};
use crate::sort::{SortInput, SortInputItem, SortOrder};
use crate::{
    Atom, Changeset, Domain, Keyword, Map, Opts, Query, Record, Resource, ResourceRef, Subject,
    SubjectRef, Value, atom,
};
use parking_lot::RwLock;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};

/// The type of an embedded resource.
pub struct EmbeddedType {
    pub name: Atom,
    pub resource: ResourceRef,
}

static TYPES: LazyLock<RwLock<HashMap<Atom, TypeRef>>> = LazyLock::new(Default::default);

thread_local! {
    static VISITED: RefCell<Vec<Resource>> = const { RefCell::new(vec![]) };
}
/// Looks at the attributes of an embedded resource, which can contain the resource itself.
struct Visit;
impl Visit {
    /// `None` when this thread is looking at the resource already.
    fn start(resource: Resource) -> Option<Visit> {
        VISITED.with_borrow_mut(|visited| {
            let is_new = !visited.contains(&resource);
            is_new.then(|| {
                visited.push(resource);
                Visit
            })
        })
    }
}
impl Drop for Visit {
    fn drop(&mut self) {
        VISITED.with_borrow_mut(Vec::pop);
    }
}

/// The type for an embedded resource. The definition of the resource is not touched, so types can
/// refer to each other.
pub fn type_for(name: Atom, resource: ResourceRef) -> TypeRef {
    if let Some(type_) = TYPES.read().get(&name) {
        return type_.clone();
    }
    TYPES
        .write()
        .entry(name)
        .or_insert_with(|| {
            let type_ = TypeRef::from_dynamic(EmbeddedType { name, resource });
            registry::register(type_.clone());
            type_
        })
        .clone()
}
/// The type of an embedded resource. Panics when the resource is not embedded.
impl From<Resource> for TypeRef {
    fn from(resource: Resource) -> Self {
        assert!(
            resource.is_embedded(),
            "{resource:?} is not a valid type, because it is not an embedded resource"
        );
        type_for(resource.name(), resource.into())
    }
}

// ----------------------------------------------------------------------------------------- Source

/// The changeset, query or action input that an embedded value is cast for, from the context of the
/// changeset of the embedded resource (`changeset.context.__source__`).
pub fn source(context: &Map) -> Option<&Subject> {
    subject(context.get_atom(atom!("__source__"))?)
}
pub(super) fn subject(value: &Value) -> Option<&Subject> {
    match value {
        Value::Opaque(source) => source.downcast_ref(),
        _ => None,
    }
}
/// Remembers the source in the constraints, unless that is turned off.
pub(super) fn include_source(constraints: &Keyword, source: SubjectRef<'_>) -> Keyword {
    let include = constraints
        .get_bool(atom!("include_source?"))
        .unwrap_or_else(|| crate::config::get().include_embedded_source_by_default);
    if include {
        constraints.clone().with(atom!("__source__"), Value::opaque(source.to_owned()))
    } else {
        constraints.clone()
    }
}
/// What the actions of an embedded resource get to know about the source.
fn source_context(source: &Subject) -> Map {
    let mut context = Map::new().with(atom!("__source__"), Value::opaque(source.clone()));
    if let Some(shared) = source.as_ref().context().get_atom(atom!("shared")) {
        context.put(atom!("shared"), shared.clone());
    }
    context
}
/// Takes over tenant, actor, shared context and domain of the source.
fn copy_source<S: ActionSubject>(subject: S, constraints: &Keyword) -> S {
    let mut subject = subject;
    if let Some(source) = composite::source_of(constraints) {
        let from = source.as_ref();
        subject = subject
            .with_tenant(from.tenant().cloned().unwrap_or(Value::Nil))
            .with_context(source_context(source));
        let private = subject.private_mut();
        private.actor = from.private().actor.clone();
        private.authorize = from.private().authorize;
        private.tracer = from.private().tracer.clone();
        if let Some(domain) = from.domain() {
            subject = subject.with_domain(domain);
        }
    }
    match constraints.get(atom!("domain")).and_then(domain_from_value) {
        Some(domain) => subject.with_domain(domain),
        None => subject,
    }
}
fn domain_from_value(value: &Value) -> Option<Domain> {
    match value {
        Value::Domain(domain) => Some(*domain),
        Value::Atom(name) => Domain::lookup(*name),
        Value::Str(name) => Domain::lookup(&**name),
        Value::Opaque(domain) => domain.downcast_ref::<crate::DomainRef>().map(|d| d.get()),
        _ => None,
    }
}

// ----------------------------------------------------------------------------------------- Errors

/// Turns the error of an action into the details of the error of the attribute that holds the
/// embedded value.
fn handle_errors(error: AshError) -> TypeError {
    let details = error
        .leaves()
        .into_iter()
        .map(|error| {
            let has_message =
                error.get_message().is_some() || error.kind() == ErrorKind::InvalidAttribute;
            if !has_message || error.kind() == ErrorKind::UnknownError {
                return Err(error.clone());
            }
            let mut vars = error.data().vars.clone();
            if let Some(field) = error.get_field() {
                vars.put(atom!("field"), field);
            }
            if !error.path().is_empty() {
                vars.put(atom!("path"), error.path());
            }
            let message = error.get_message().unwrap_or(error_message("is invalid")).to_owned();
            Ok(ErrorDetail { message, vars })
        })
        .collect();
    TypeError::from_details(details)
}
/// Adds the position in a list to an error.
fn at_index(error: TypeError, index: usize) -> TypeError {
    let details = error.into_details().into_iter().map(|detail| match detail {
        Ok(mut detail) => {
            detail.vars.put(atom!("index"), index);
            prepend_path(&mut detail.vars, index);
            Ok(detail)
        }
        Err(error) => Err(error.at_path(&[Value::from(index)])),
    });
    TypeError::from_details(details.collect())
}
/// Makes an error name a field, whatever it was about before (`Ash.Helpers.error_with_context/2`).
fn about_field(error: TypeError, field: Atom) -> TypeError {
    let details = error.into_details().into_iter().map(|detail| match detail {
        Ok(mut detail) => {
            detail.vars.put(atom!("field"), field);
            Ok(detail)
        }
        Err(error) => Err(composite::error_in_field(error, field)),
    });
    TypeError::from_details(details.collect())
}

// ------------------------------------------------------------------------- Records inside of values

/// Runs `f` on records that are given as values.
pub(super) fn map_records(
    values: Vec<Value>,
    f: impl FnOnce(Vec<Record>) -> Result<Vec<Record>>,
) -> Result<Vec<Value>> {
    let records = values
        .into_iter()
        .map(|value| match value {
            Value::Record(record) => Ok(Arc::unwrap_or_clone(record)),
            other => Err(AshError::framework(format!("can not load on {other:?}"))),
        })
        .collect::<Result<Vec<Record>>>()?;
    Ok(f(records)?.into_iter().map(Value::from).collect())
}
/// Whether to authorize the `load` constraint. Casting does not know the actor, so other records are
/// loaded for nobody in particular. Reads load them again, for the actor that they have.
fn authorize_load(resource: Resource, load: &LoadStatement) -> Option<bool> {
    let loads_records = load.names().iter().any(|name| resource.relationship(*name).is_some());
    Some(loads_records)
}
/// Casting does not know the actor, so what nobody may see is not decided yet: that would hide the
/// fields from everybody. Reads decide it when they load on the values.
fn without_visibility(mut records: Vec<Record>) -> Vec<Record> {
    for record in &mut records {
        record.calculations.0.retain(|key, _| visibility_fields(key).is_none());
    }
    records
}
pub(super) fn path_loaded(value: &Value, path: &[Atom], opts: &LoadedOpts) -> bool {
    crate::load::loaded(value, &LoadStatement::at_path(path, LoadStatement::new()), opts)
}
pub(super) fn merge_loads(
    resource: Resource,
    left: &LoadStatement,
    right: &LoadStatement,
    context: &MergeLoadContext,
) -> Result<LoadStatement> {
    let query = Query::new(resource).load(left.clone());
    if let Some(error) = query.to_error() {
        return Err(error);
    }
    let added = Query::new(resource).load(right.clone());
    if !added.valid {
        // This only is an error when there is something to load it on.
        return Ok(left.clone().merge(right.clone()));
    }
    let merged = if context.calc_name.is_nil() {
        query.merge_load(added)
    } else {
        calculations::merge_query_load(query, &added, context)?
    };
    if let Some(error) = merged.to_error() {
        return Err(error);
    }
    // Loading on a record keeps the default attributes, like loading a relationship does.
    let mut statement = merged.load_statement();
    statement.extend(LoadStatement::from(merged.select.unwrap_or_default()));
    Ok(statement)
}
pub(super) fn rewrites(
    resource: Resource,
    merged_load: &LoadStatement,
    calculation: &QueryCalculation,
) -> Vec<Rewrite> {
    calculations::all_rewrites(&Query::new(resource).load(merged_load.clone()), calculation)
}
pub(super) fn rewrite(value: Value, rewrites: &[Rewrite]) -> Value {
    calculations::rewrite(rewrites, value)
}
/// Applies field policies to some fields of records that did not come from a read action.
pub(super) fn apply_field_level_auth(
    resource: Resource,
    records: Vec<Record>,
    fields: &[Atom],
    opts: &Opts,
) -> Result<Vec<Record>> {
    let mut opts = opts.clone();
    opts.for_fields = Some(fields.to_vec());
    resource.authorizers().iter().try_fold(records, |records, authorizer| {
        authorizer.apply_field_level_auth(resource, records, &opts)
    })
}

// ---------------------------------------------------------------------------------------- Actions

/// Whether an action does nothing but set the attributes it accepts.
fn is_plain(resource: Resource, action: &Action) -> bool {
    action.steps.is_empty()
        && !action.is_manual()
        && action.emits.is_empty()
        && action.notifiers.is_empty()
        && action.error_handler.is_none()
        && resource.changes(action.type_).next().is_none()
        && resource.validations(action.type_).next().is_none()
        && resource.notifiers().is_empty()
        && resource.relationships().is_empty()
}

impl EmbeddedType {
    fn resource(&self) -> Resource {
        self.resource.get()
    }
    fn is_instance(&self, value: &Value) -> bool {
        value.as_record().is_some_and(|record| record.resource.name() == self.name)
    }
    /// The action named by a constraint, or the primary one.
    fn action(
        &self,
        constraints: &Keyword,
        option: Atom,
        type_: ActionType,
    ) -> TypeResult<&'static Arc<Action>> {
        let resource = self.resource();
        match constraints.get(option).and_then(Value::as_text) {
            Some(name) => resource.action(name).ok_or_else(|| {
                AshError::new(ErrorKind::NoSuchAction)
                    .resource(resource)
                    .with("action", Atom::new(name))
                    .with("type", type_.as_atom())
                    .into()
            }),
            None => Ok(resource.require_primary_action(type_)?),
        }
    }
    fn opts(&self, constraints: &Keyword) -> Opts {
        let mut opts = Opts::new();
        opts.domain = maybe_embedded_domain(self.resource());
        opts.skip_unknown_inputs = Some(self.skip_unknown_inputs(constraints));
        opts
    }
    /// The primary key and the tag of a union are never unknown input.
    fn skip_unknown_inputs(&self, constraints: &Keyword) -> Accept {
        let configured = constraints.fetch(atom!("skip_unknown_inputs")).wrap_list();
        let tag = constraints.get(atom!("__union_tag__")).and_then(Value::as_text);
        let names = (self.resource().primary_key().iter().copied())
            .chain(tag.map(Atom::new))
            .chain(configured.iter().filter_map(Value::as_text).map(Atom::new));
        Accept::Names(names.collect())
    }
    /// Options for bulk actions, which do not start from a changeset that knows the source.
    fn bulk_opts(&self, constraints: &Keyword) -> Opts {
        let mut opts = self.opts(constraints);
        if let Some(source) = composite::source_of(constraints) {
            let from = source.as_ref();
            opts.context = Some(source_context(source));
            opts.actor = from.private().actor.clone();
            opts.authorize = from.private().authorize;
            opts.tracer = from.private().tracer.clone();
            opts.tenant = from.tenant().cloned();
        }
        opts.sorted(true)
            .return_records(true)
            .return_errors(true)
            .batch_size(1_000_000_000)
            .strategy(&[BulkStrategy::Stream])
    }

    fn create(&self, input: Map, constraints: &Keyword) -> TypeResult {
        let action = self.action(constraints, atom!("create_action"), ActionType::Create)?;
        let changeset = copy_source(Changeset::new(self.resource()), constraints);
        let changeset =
            Changeset::for_create(changeset, action.name, input, self.opts(constraints));
        crate::create(changeset, ()).map(Value::from).map_err(handle_errors)
    }
    fn update(&self, record: &Record, input: Map, constraints: &Keyword) -> TypeResult {
        let action = self.action(constraints, atom!("update_action"), ActionType::Update)?;
        let changeset = copy_source(Changeset::new(record), constraints);
        let changeset =
            Changeset::for_update(changeset, action.name, input, self.opts(constraints));
        crate::update(changeset, ()).map(Value::from).map_err(handle_errors)
    }
    fn destroy(&self, record: &Record, constraints: &Keyword) -> TypeResult<()> {
        let action = self.action(constraints, atom!("destroy_action"), ActionType::Destroy)?;
        let changeset = copy_source(Changeset::new(record), constraints);
        let changeset =
            Changeset::for_destroy(changeset, action.name, Map::new(), self.opts(constraints));
        crate::destroy(changeset, ()).map(|_| ()).map_err(handle_errors)
    }

    // Primary keys

    /// The primary key, when input can say which record it is about.
    fn matching_key(&self) -> Option<&'static [Atom]> {
        let resource = self.resource();
        let key = resource.primary_key();
        let public = |name: &Atom| resource.attribute(*name).is_some_and(|field| field.public);
        key.iter().any(public).then_some(key)
    }
    /// The primary key in uncast input, unless it is incomplete or invalid.
    fn key_of_input(&self, input: &Value, key: &[Atom]) -> Option<Vec<Value>> {
        let resource = self.resource();
        key.iter()
            .map(|name| {
                let attribute = resource.attribute(*name)?;
                let value = composite::fetch_field(input, *name)?;
                api::cast_input(&attribute.type_, value, &attribute.constraints).ok()
            })
            .collect()
    }

    // Creating many

    /// Creates records for the items of a list. Items that are records already are kept.
    fn create_many(&self, values: Vec<Value>, constraints: &Keyword) -> TypeResult<Vec<Value>> {
        if values.iter().all(|value| self.is_instance(value)) {
            return Ok(values);
        }
        let resource = self.resource();
        let action = self.action(constraints, atom!("create_action"), ActionType::Create)?;
        if is_plain(resource, action) && resource.authorizers().is_empty() {
            let creator = PlainCreate::new(resource, action, constraints);
            return values
                .into_iter()
                .enumerate()
                .map(|(index, value)| match value {
                    value if self.is_instance(&value) => Ok(value),
                    Value::Map(input) => creator
                        .create(Arc::unwrap_or_clone(input))
                        .map(Value::from)
                        .map_err(|error| at_index(error, index)),
                    Value::Keyword(input) => creator
                        .create(Arc::unwrap_or_clone(input).into())
                        .map(Value::from)
                        .map_err(|error| at_index(error, index)),
                    _ => Err(at_index(error_message("is invalid").into(), index)),
                })
                .collect();
        }
        let mut out = values;
        let mut positions = vec![];
        let mut inputs = vec![];
        for (index, value) in out.iter().enumerate() {
            match value {
                value if self.is_instance(value) => {}
                Value::Map(input) => {
                    positions.push(index);
                    inputs.push((**input).clone());
                }
                _ => return Err(at_index(error_message("is invalid").into(), index)),
            }
        }
        let result = crate::bulk_create(inputs, resource, action.name, self.bulk_opts(constraints));
        if !result.is_success() {
            // Positions in the errors only count the items that were created.
            let errors = result.errors.unwrap_or_default().into_iter().flat_map(|error| {
                error
                    .leaves()
                    .into_iter()
                    .cloned()
                    .map(|mut error| {
                        if let Some(Value::Int(index)) = error.data_mut().path.first_mut()
                            && let Some(position) = positions.get(*index as usize)
                        {
                            *index = *position as i128;
                        }
                        error
                    })
                    .collect::<Vec<_>>()
            });
            return Err(TypeError::Errors(errors.collect()));
        }
        for (position, record) in positions.into_iter().zip(result.records.unwrap_or_default()) {
            out[position] = record.into();
        }
        Ok(out)
    }

    // Atomics

    /// Why the values can not be set without looking at the existing ones, if that is the case.
    fn not_atomic_reason(&self, constraints: &Keyword, value: Option<&Value>) -> Option<String> {
        const REASON: &str = "\
Embedded attributes do not support atomic updates unless one of the following is true:

- it has no primary key
- `constraints[:on_update]` is set to `:replace`

Or all of the following are true:

- the update action accepts all public attributes and has no changes
- there are no changes or validations on the action
- there are no notifiers, or relationships defined on the resource
";
        fn has_all(value: &Value, names: &[Atom]) -> bool {
            match value {
                Value::Nil => true,
                Value::List(items) => items.iter().all(|item| has_all(item, names)),
                value if composite::is_map(value) => {
                    names.iter().all(|name| value.get_field(*name).is_some())
                }
                _ => false,
            }
        }
        if replaces(constraints) {
            return None;
        }
        let resource = self.resource();
        let allowed = self
            .action(constraints, atom!("update_action"), ActionType::Update)
            .is_ok_and(|action| {
                let names: Vec<Atom> = resource.public_attributes().map(|a| a.name).collect();
                is_plain(resource, action)
                    && names.iter().all(|name| action.accepted().contains(name))
                    && value.is_none_or(|value| has_all(value, &names))
            });
        (!allowed).then(|| REASON.to_owned())
    }
}

/// Reads the `sort` constraint: names, optionally with a direction, like the `sort` of queries.
fn sort_from_value(sort: &Value) -> Result<SortInput> {
    let invalid = || AshError::new(ErrorKind::InvalidSort).with("sort", sort.clone());
    let item = |name: &Value, order: Option<&Value>| -> Result<SortInputItem> {
        let mut item = SortInputItem::from(name.as_text().ok_or_else(invalid)?);
        if let Some(order) = order {
            item.order = order.as_text().and_then(SortOrder::parse).ok_or_else(invalid)?;
        }
        Ok(item)
    };
    if let Value::Opaque(sort) = sort {
        return sort.downcast_ref::<SortInput>().cloned().ok_or_else(invalid);
    }
    if let Some(keyword) = composite::as_keyword(sort) {
        let items = keyword.iter().map(|(name, order)| item(&Value::Atom(*name), Some(order)));
        return items.collect::<Result<_>>().map(SortInput);
    }
    let items = sort.clone().wrap_list().into_iter().map(|entry| match entry.as_tuple() {
        Some([name, order]) => item(name, Some(order)),
        _ => item(&entry, None),
    });
    items.collect::<Result<_>>().map(SortInput)
}
fn replaces(constraints: &Keyword) -> bool {
    constraints.get(atom!("on_update")).and_then(Value::as_text) == Some("replace")
}
const ONLY_LITERALS: &str = "Embedded attributes do not support atomic updates with expressions, \
                             only literal values.";

// ----------------------------------------------------------------------------------- Plain creates

/// Creates records of a resource whose create action does nothing but accept attributes, without
/// going through a changeset for every one of them.
struct PlainCreate<'a> {
    resource: Resource,
    action: &'a Action,
    skip_unknown_inputs: Vec<Value>,
    /// A record with the defaults that all records share.
    base: Record,
    /// Attributes whose default is computed for every record.
    defaults: Vec<(&'static Attribute, &'static DefaultValue)>,
    required: Vec<Atom>,
}
fn resolve_default(attribute: &Attribute, default: &DefaultValue) -> Value {
    let value = default.resolve();
    api::cast_input(&attribute.type_, value.clone(), &attribute.constraints).unwrap_or(value)
}
impl<'a> PlainCreate<'a> {
    fn new(resource: Resource, action: &'a Action, constraints: &Keyword) -> Self {
        let mut base = Record::new(resource);
        let mut defaults = vec![];
        for attribute in resource.attributes() {
            match &attribute.default {
                None => {}
                Some(default @ DefaultValue::Lazy(_)) if !attribute.match_other_defaults => {
                    defaults.push((attribute, default))
                }
                Some(default) => {
                    base.put(attribute.name, resolve_default(attribute, default));
                }
            }
        }
        let required = |attribute: &&Attribute| {
            let name = attribute.name;
            action.accepted().contains(&name)
                && !action.allow_nil_input.contains(&name)
                && (!attribute.allow_nil || action.require_attributes.contains(&name))
        };
        PlainCreate {
            resource,
            action,
            skip_unknown_inputs: constraints.fetch(atom!("skip_unknown_inputs")).wrap_list(),
            required: resource.attributes().iter().filter(required).map(|a| a.name).collect(),
            base,
            defaults,
        }
    }
    fn skips(&self, name: &str) -> bool {
        let mut names = self.skip_unknown_inputs.iter().filter_map(Value::as_text);
        names.any(|skipped| skipped == "*" || skipped == name)
    }
    fn create(&self, input: Map) -> TypeResult<Record> {
        let mut record = self.base.clone();
        for (attribute, default) in &self.defaults {
            record.put(attribute.name, resolve_default(attribute, default));
        }
        for (key, value) in input {
            let Some(attribute) = key
                .as_text()
                .and_then(Atom::existing)
                .and_then(|name| self.resource.attribute(name))
            else {
                continue;
            };
            if !self.action.accepted().contains(&attribute.name) {
                if self.skips(&attribute.name) {
                    continue;
                }
                return Err(self.no_such_input(key).into());
            }
            let value = api::handle_indexed_maps(&attribute.type_, value);
            let cast = api::cast(&attribute.type_, value.clone(), &attribute.constraints);
            let cast = cast.map_err(|error| {
                TypeError::Errors(api::errors_for_field(
                    error,
                    attribute.name,
                    ErrorKind::InvalidAttribute,
                    Some(&value),
                ))
            })?;
            record.put(attribute.name, cast);
        }
        match self.required.iter().find(|name| record.value(**name).is_nil()) {
            Some(name) => {
                Err(AshError::required(*name, "attribute").resource(self.resource).into())
            }
            None => Ok(record),
        }
    }
    fn no_such_input(&self, input: Value) -> AshError {
        let inputs = self.resource.action_inputs(self.action.name);
        crate::changeset::no_such_input(self.resource, self.action, &input, inputs)
    }
}

// -------------------------------------------------------------------------------------- Uniqueness

/// Finds a key that two of the records have in common.
fn find_duplicates(resource: Resource, records: &[Value]) -> Option<&'static UniqueKey> {
    if records.len() < 2 {
        return None;
    }
    resource.unique_keys().iter().find(|key| {
        let attributes: Vec<&Arc<Attribute>> =
            key.keys.iter().filter_map(|name| resource.attribute(*name)).collect();
        let values_of = |record: &Value| -> Option<Vec<Value>> {
            let values: Vec<Value> =
                attributes.iter().map(|attribute| record.field(attribute.name)).collect();
            let ignored = key.nils_distinct && values.iter().any(Value::is_nil);
            (!ignored).then_some(values)
        };
        let keys = records.iter().filter_map(values_of);
        if attributes.iter().all(|attribute| api::simple_equality(&attribute.type_)) {
            let mut seen = HashSet::new();
            return !keys.into_iter().all(|key| seen.insert(key));
        }
        let keys: Vec<Vec<Value>> = keys.collect();
        let same = |left: &[Value], right: &[Value]| {
            attributes.iter().zip(left.iter().zip(right)).all(|(attribute, (left, right))| {
                api::equal(&attribute.type_, left, right, &attribute.constraints)
            })
        };
        keys.iter().enumerate().any(|(i, left)| keys[i + 1..].iter().any(|right| same(left, right)))
    })
}

impl Type for EmbeddedType {
    fn name(&self) -> Atom {
        self.name
    }
    fn embedded(&self) -> bool {
        true
    }
    fn embedded_resource(&self) -> Option<Resource> {
        Some(self.resource())
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::Map
    }
    fn acts_as(&self, _constraints: &Keyword) -> Option<TypeRef> {
        Some(TypeRef::new(&super::map::MapType))
    }
    fn constraints(&self) -> Vec<ConstraintSpec> {
        let names = vec![ConstraintKind::Atom, ConstraintKind::String, ConstraintKind::List];
        let on_update = ["update", "replace", "update_on_match"].map(Value::atom).to_vec();
        vec![
            ConstraintSpec::new(
                "sort",
                ConstraintKind::Any,
                "A sort to be applied when casting the data. Only relevant for lists. The sort is \
                 not applied when reading the data, so if the sort changes you will need to fix it \
                 in your database or wait for the data to be written again, at which point it will \
                 be sorted when casting.",
            ),
            ConstraintSpec::new(
                "load",
                ConstraintKind::Any,
                "A list of calculations to load on the resource. Aggregates are not supported on \
                 embedded resources.",
            ),
            ConstraintSpec::new(
                "domain",
                ConstraintKind::Any,
                "The domain to use when interacting with the resource. Defaults to the domain of \
                 the source changeset.",
            ),
            ConstraintSpec::new(
                "create_action",
                ConstraintKind::Atom,
                "The action to use on the resource when creating an embed. The primary is used by \
                 default.",
            ),
            ConstraintSpec::new(
                "update_action",
                ConstraintKind::Atom,
                "The action to use on the resource when updating an embed. The primary is used by \
                 default.",
            ),
            ConstraintSpec::new(
                "destroy_action",
                ConstraintKind::Atom,
                "The action to use on the resource when destroying an embed. The primary is used \
                 by default.",
            ),
            ConstraintSpec::new(
                "read_action",
                ConstraintKind::Atom,
                "The read action to use when reading the embed. The primary is used by default.",
            ),
            ConstraintSpec::new(
                "include_source?",
                ConstraintKind::Bool,
                "Whether to include the source changeset in the context. Defaults to the \
                 `include_embedded_source_by_default` setting.",
            ),
            ConstraintSpec::new(
                "skip_unknown_inputs",
                ConstraintKind::Or(names),
                "A list of unknown inputs to skip when casting the embed, or `:*` to skip all \
                 unknown inputs. For a list of embeds, set it in the `items` constraints.",
            ),
            ConstraintSpec::new(
                "on_update",
                ConstraintKind::OneOf(on_update),
                "Whether or not setting the value should update the existing value, replace it, or \
                 update it if the primary key's match. If there is no primary key, \
                 `update_on_match` is the same as `replace`.",
            )
            .default(atom!("update_on_match")),
        ]
    }
    fn include_source(&self, constraints: &Keyword, source: SubjectRef<'_>) -> Keyword {
        include_source(constraints, source)
    }

    // Casting
    fn matches_type(&self, value: &Value, _constraints: &Keyword) -> bool {
        self.is_instance(value)
    }
    fn cast_input(&self, value: Value, constraints: &Keyword) -> TypeResult {
        match value {
            Value::Nil => Ok(Value::Nil),
            value if self.is_instance(&value) => Ok(value),
            Value::Map(input) => self.create(Arc::unwrap_or_clone(input), constraints),
            _ => Err(TypeError::Invalid),
        }
    }
    fn cast_input_array(
        &self,
        values: Vec<Value>,
        constraints: &Keyword,
    ) -> TypeResult<Vec<Value>> {
        self.create_many(values, constraints)
    }
    fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.cast_from_embedded(value, constraints)
    }
    fn cast_from_embedded(&self, value: Value, constraints: &Keyword) -> TypeResult {
        if value.is_nil() {
            return Ok(value);
        }
        if !composite::is_map(&value) {
            return Err(TypeError::Invalid);
        }
        let resource = self.resource();
        let mut record = Record::new(resource);
        for attribute in resource.attributes() {
            if let Some(value) = composite::fetch_field(&value, attribute.source) {
                let cast = api::cast_from_embedded(&attribute.type_, value, &attribute.constraints)
                    .map_err(|error| about_field(error, attribute.name))?;
                record.put(attribute.name, cast);
            }
        }
        let load = LoadStatement::from_value(&constraints.fetch(atom!("load")))?;
        if load.is_empty() {
            return Ok(record.into());
        }
        let action = self.action(constraints, atom!("read_action"), ActionType::Read)?;
        let opts = Opts { authorize: authorize_load(resource, &load), ..self.opts(constraints) };
        // Reading it instead would leave out the fields that nobody may see.
        let query = Query::new(resource).load(load).for_read(action.name, Map::new(), opts);
        let records = crate::load_query(vec![record], query, ()).map_err(handle_errors)?;
        let record = without_visibility(records).into_iter().next();
        record.map(Value::from).ok_or(TypeError::Invalid)
    }
    fn dump_to_native(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        if value.is_nil() {
            return Ok(value);
        }
        if !composite::is_map(&value) {
            return Err(TypeError::Invalid);
        }
        let resource = self.resource();
        let mut map = Map::new();
        for attribute in resource.attributes() {
            let value = match composite::fetch_atom_field(&value, attribute.name) {
                None | Some(Value::NotLoaded(_)) => continue,
                Some(Value::ForbiddenField(field)) => field.original_value.clone(),
                Some(value) => value,
            };
            let dumped = api::dump_to_embedded(&attribute.type_, value, &attribute.constraints)
                .map_err(|error| about_field(error, attribute.name))?;
            if resource.dsl.embed_nil_values || !dumped.is_nil() {
                map.put(attribute.source, dumped);
            }
        }
        Ok(map.into())
    }

    fn apply_constraints(&self, value: Value, constraints: &Keyword) -> TypeResult {
        let load = LoadStatement::from_value(&constraints.fetch(atom!("load")))?;
        match value {
            Value::Record(record) if !load.is_empty() => {
                let resource = self.resource();
                let opts = Opts {
                    domain: maybe_embedded_domain(resource),
                    authorize: authorize_load(resource, &load),
                    ..Opts::new()
                };
                let records = vec![Arc::unwrap_or_clone(record)];
                let records = without_visibility(crate::load(records, load, opts.lazy(true))?);
                records.into_iter().next().map(Value::from).ok_or(TypeError::Invalid)
            }
            value => Ok(value),
        }
    }
    fn custom_apply_constraints_array(&self) -> bool {
        true
    }
    /// Checks that no two items have the same primary key or identity, and sorts and loads.
    fn apply_constraints_array(
        &self,
        values: Vec<Value>,
        constraints: &Keyword,
    ) -> TypeResult<Vec<Value>> {
        let resource = self.resource();
        if let Some(key) = find_duplicates(resource, &values) {
            let type_ = match key.type_ {
                UniqueKeyType::PrimaryKey => "primary key",
                UniqueKeyType::Identity => "identity",
            };
            let nils =
                if key.nils_distinct { " with `nil` values considered distinct" } else { "" };
            let keys: Vec<&str> = key.keys.iter().map(|name| name.as_str()).collect();
            return Err(TypeError::detail(
                format!("items must be unique on {type_} with keys %{{keys}}{nils}"),
                Keyword::new().with(atom!("keys"), keys.join(",")),
            ));
        }
        let sort = constraints.fetch(atom!("sort"));
        let load = LoadStatement::from_value(&constraints.fetch(atom!("load")))?;
        if sort.is_nil() && load.is_empty() {
            return Ok(values);
        }
        let changed = map_records(values, |records| {
            let opts = Opts {
                domain: maybe_embedded_domain(resource),
                authorize: authorize_load(resource, &load),
                ..Opts::new()
            };
            let query = copy_source(Query::new(resource), constraints).load(load);
            let records = if sort.is_nil() {
                records
            } else {
                let sorted = Query::new(resource).sort(sort_from_value(&sort)?);
                sorted.apply_to(records, opts.clone().authorize(false))?
            };
            Ok(without_visibility(crate::load_query(records, query, opts)?))
        });
        Ok(changed?)
    }

    // Changes
    fn handles_change(&self) -> bool {
        true
    }
    /// Destroys a value that is replaced by one with another primary key.
    fn handle_change(&self, old: &Value, new: Value, constraints: &Keyword) -> TypeResult {
        let Some(old) = old.as_record() else {
            return Ok(new);
        };
        if !new.is_nil() {
            let same_key =
                |key: &[Atom]| key.iter().all(|name| old.value(*name) == new.field(*name));
            match self.matching_key() {
                Some(key) if !replaces(constraints) && !same_key(key) => {}
                _ => return Ok(new),
            }
        }
        self.destroy(old, constraints)?;
        Ok(new)
    }
    /// Updates the existing value when the input is about the same record.
    fn prepare_change(&self, old: &Value, new: Value, constraints: &Keyword) -> TypeResult {
        let new = match new {
            Value::Str(text) if text.is_empty() => Value::Nil,
            new => new,
        };
        // Keyword lists work as input for the update action, too.
        let input = match &new {
            Value::Map(input) => Some((**input).clone()),
            new => new.to_keyword().map(Map::from),
        };
        let (Some(old), Some(input), false) = (old.as_record(), input, replaces(constraints))
        else {
            return Ok(new);
        };
        if let Some(key) = self.matching_key() {
            let old_key = key.iter().map(|name| old.value(*name));
            match self.key_of_input(&new, key) {
                Some(new_key) if new_key.iter().cloned().eq(old_key) => {}
                _ => return Ok(new),
            }
        }
        self.update(old, input, constraints)
    }
    fn handle_change_array_enabled(&self) -> bool {
        true
    }
    /// Destroys the old values that are not in the new list.
    fn handle_change_array(
        &self,
        old: &[Value],
        new: Vec<Value>,
        constraints: &Keyword,
    ) -> TypeResult<Vec<Value>> {
        let key = self.resource().primary_key();
        let key_of =
            |value: &Value| -> Vec<Value> { key.iter().map(|name| value.field(*name)).collect() };
        let kept: HashSet<Vec<Value>> =
            if key.is_empty() { HashSet::new() } else { new.iter().map(key_of).collect() };
        let removed: Vec<Record> = old
            .iter()
            .filter(|value| key.is_empty() || !kept.contains(&key_of(value)))
            .filter_map(|value| value.as_record().cloned())
            .collect();
        if removed.is_empty() {
            return Ok(new);
        }
        let action = self.action(constraints, atom!("destroy_action"), ActionType::Destroy)?;
        let result =
            crate::bulk_destroy(removed, action.name, Map::new(), self.bulk_opts(constraints));
        if result.is_success() {
            return Ok(new);
        }
        let details = result
            .errors
            .unwrap_or_default()
            .into_iter()
            .flat_map(|error| handle_errors(error).into_details());
        Err(TypeError::from_details(details.collect()))
    }
    fn prepare_change_array_enabled(&self) -> bool {
        true
    }
    /// Updates the existing values that items are about.
    fn prepare_change_array(
        &self,
        old: &[Value],
        new: Vec<Value>,
        constraints: &Keyword,
    ) -> TypeResult<Vec<Value>> {
        let Some(key) = self.matching_key() else {
            return Ok(new);
        };
        let existing: HashMap<Vec<Value>, &Record> = old
            .iter()
            .filter_map(Value::as_record)
            .rev()
            .map(|record| (key.iter().map(|name| record.value(*name)).collect(), record))
            .collect();
        new.into_iter()
            .enumerate()
            .map(|(index, item)| {
                let Value::Map(input) = &item else {
                    return Ok(item);
                };
                match self.key_of_input(&item, key).and_then(|key| existing.get(&key)) {
                    Some(record) => self
                        .update(record, (**input).clone(), constraints)
                        .map_err(|error| at_index(error, index)),
                    None => Ok(item),
                }
            })
            .collect()
    }

    // Atomics
    fn may_support_atomic_update(&self, constraints: &Keyword) -> bool {
        self.resource().primary_key().is_empty()
            || self.not_atomic_reason(constraints, None).is_none()
    }
    fn cast_atomic(&self, value: Expr, constraints: &Keyword) -> TypeResult<Atomic> {
        let Some(value) = value.to_value() else {
            return Ok(Atomic::NotAtomic(ONLY_LITERALS.into()));
        };
        if let Some(reason) = self.not_atomic_reason(constraints, Some(&value)) {
            return Ok(Atomic::NotAtomic(reason));
        }
        Ok(Atomic::Atomic(Expr::value(self.cast_input(value, constraints)?)))
    }
    fn cast_atomic_array(&self, value: Expr, constraints: &Keyword) -> TypeResult<Atomic> {
        let Some(value) = value.to_value() else {
            return Ok(Atomic::NotAtomic(ONLY_LITERALS.into()));
        };
        if !self.resource().primary_key().is_empty() {
            return Ok(Atomic::NotAtomic(
                "Embedded attributes do not support atomic updates unless they have no primary \
                 key, or `constraints[:on_update]` is set to `:replace`, or the update action \
                 accepts all public attributes and has no changes.\n"
                    .into(),
            ));
        }
        if let Some(reason) = self.not_atomic_reason(constraints, Some(&value)) {
            return Ok(Atomic::NotAtomic(reason));
        }
        Ok(Atomic::Atomic(match value {
            Value::Nil => Expr::value(()),
            Value::List(items) => {
                Expr::value(self.create_many(Arc::unwrap_or_clone(items), constraints)?)
            }
            _ => return Err(TypeError::Invalid),
        }))
    }

    /// Generates input for the create action.
    fn generator(&self, constraints: &Keyword) -> Option<Gen> {
        let action = self.action(constraints, atom!("create_action"), ActionType::Create).ok()?;
        composite::generate_once(self.name, || {
            let input = crate::generator::action_input(self.resource(), action.name, Map::new());
            Some(input.map(Value::from))
        })
    }

    // Comparison
    fn equal(&self, left: &Value, right: &Value, _constraints: &Keyword) -> bool {
        if self.is_instance(left) && self.is_instance(right) {
            return self.resource().attributes().iter().all(|attribute| {
                let (left, right) = (left.field(attribute.name), right.field(attribute.name));
                api::equal(&attribute.type_, &left, &right, &attribute.constraints)
            });
        }
        composite::is_map(left) && composite::is_map(right) && left.loose_eq(right)
    }
    fn simple_equality(&self) -> bool {
        false
    }
    fn storage_stability(&self, _constraints: &Keyword) -> StorageStability {
        let resource = self.resource();
        // A tree is as stable as everything else in it.
        let Some(_visit) = Visit::start(resource) else { return StorageStability::Stable };
        composite::least_stable(
            (resource.attributes().iter())
                .map(|attribute| api::storage_stability(&attribute.type_, &attribute.constraints)),
        )
    }

    // Loading
    fn can_load(&self, _constraints: &Keyword) -> bool {
        true
    }
    fn load(
        &self,
        values: Vec<Value>,
        load: &LoadStatement,
        constraints: &Keyword,
        context: &TypeLoadContext,
    ) -> Result<Vec<Value>> {
        let resource = self.resource();
        let names: Vec<&str> = resource.public_attributes().map(|a| a.name.as_str()).collect();
        let always = LoadStatement::from_value(&constraints.fetch(atom!("load")))?;
        let mut query = Query::new(resource).select(&names).load(always).load(load.clone());
        // The domain accepted the action that found the values, also if it did not authorize.
        query.private.internal = context.authorize == Some(false);
        let opts = composite::load_opts(context);
        map_records(values, |records| crate::load_query(records, query, opts))
    }
    fn loaded(
        &self,
        value: &Value,
        path: &[Atom],
        _constraints: &Keyword,
        opts: &LoadedOpts,
    ) -> bool {
        path_loaded(value, path, opts)
    }
    fn merge_load(
        &self,
        left: &LoadStatement,
        right: &LoadStatement,
        _constraints: &Keyword,
        context: &MergeLoadContext,
    ) -> Result<LoadStatement> {
        merge_loads(self.resource(), left, right, context)
    }
    fn get_rewrites(
        &self,
        merged_load: &LoadStatement,
        calculation: &QueryCalculation,
        _constraints: &Keyword,
    ) -> Vec<Rewrite> {
        rewrites(self.resource(), merged_load, calculation)
    }
    fn rewrite(&self, value: Value, by: &[Rewrite], _constraints: &Keyword) -> Value {
        rewrite(value, by)
    }
}
