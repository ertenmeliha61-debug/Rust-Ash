//! Inserts data directly through the data layer, for tests (`Ash.Seed`).
//!
//! Attributes are cast, defaults are set, and related records are created along the way, but no
//! action runs: there are no changes, validations, authorization or notifications. In input, an
//! attribute that is `nil` in a record counts as not given; use [`keep_nil`] to store `nil`.

use crate::actions::helpers::put_write_as_of;
use crate::data_layer::{self, Upserted};
use crate::resource::{ActionType, Identity, MultitenancyStrategy, Relationship, RelationshipType};
use crate::value::RecordState;
use crate::{AshError, Atom, Changeset, ErrorKind, Map, Opts, Record, Resource, Result, Value};
use std::sync::Arc;

/// Input for an attribute that is `nil`, instead of its default.
pub fn keep_nil() -> Value {
    Value::atom("__keep_nil__")
}
/// Input for an attribute that is ignored, so that its default is used.
pub fn skip() -> Value {
    Value::atom("__skip__")
}
fn is_marker(value: &Value, marker: &str) -> bool {
    matches!(value, Value::Atom(name) if *name == marker)
}

/// Creates a record from attributes and relationships, without running an action. The `tenant` and
/// `as_of` options are used.
///
/// ```
/// use ash::prelude::*;
/// use ash::seed::seed;
/// # resource! {
/// #     pub Author, domain: Blog, data_layer: Ets;
/// #     attributes { uuid_primary_key :id  attribute :name, :string }
/// #     actions { defaults [:read] }
/// # }
/// # resource! {
/// #     pub Post, domain: Blog, data_layer: Ets;
/// #     attributes { uuid_primary_key :id  attribute :title, :string }
/// #     relationships { belongs_to :author, Author  has_many :comments, Comment }
/// #     actions { defaults [:read] }
/// # }
/// # resource! {
/// #     pub Comment, domain: Blog, data_layer: Ets;
/// #     attributes { uuid_primary_key :id  attribute :body, :string }
/// #     relationships { belongs_to :post, Post }
/// #     actions { defaults [:read] }
/// # }
/// # domain! { pub Blog; resources { resource Author  resource Post  resource Comment } }
///
/// # fn main() -> ash::Result<()> {
/// let input = map! {
///     title: "Hello",
///     author: map! { name: "Ted" },
///     comments: list![map! { body: "First!" }],
/// };
/// let post = seed(Post, input, ())?;
/// assert_eq!(post["author"].field("name"), "Ted".into());
/// assert_eq!(ash::count(Comment, ())?, 1);
/// # Ok(())
/// # }
/// ```
pub fn seed(
    resource: impl Into<Resource>,
    input: impl Into<Map>,
    opts: impl Into<Opts>,
) -> Result<Record> {
    create(resource.into(), input.into(), &opts.into(), &|changeset| {
        Ok(data_layer::create(changeset.resource, changeset)?)
    })
}
/// [`seed`] for many records.
pub fn seed_many(
    resource: impl Into<Resource>,
    inputs: impl IntoIterator<Item = impl Into<Map>>,
    opts: impl Into<Opts>,
) -> Result<Vec<Record>> {
    let (resource, opts) = (resource.into(), opts.into());
    inputs.into_iter().map(|input| seed(resource, input, opts.clone())).collect()
}
/// Creates a record that was built with [`Record::build`]. A record that was loaded already is
/// returned as it is. The tenant and `as_of` in its metadata are used, unless there are options.
pub fn seed_record(record: Record, opts: impl Into<Opts>) -> Result<Record> {
    seed_with(record, Map::new(), opts)
}
/// Creates a record from another one, with some of its fields replaced.
pub fn seed_with(record: Record, input: impl Into<Map>, opts: impl Into<Opts>) -> Result<Record> {
    let (input, mut opts) = (input.into(), opts.into());
    if record.state == RecordState::Loaded && input.is_empty() {
        return Ok(record);
    }
    if opts.tenant.is_none() {
        opts.tenant = record.get_metadata("tenant").cloned();
    }
    if opts.as_of.is_none() {
        opts.as_of = record.get_metadata("as_of").cloned().map(Into::into);
    }
    seed(record.resource, record_input(&record).merge(input), opts)
}

/// Creates or updates by the keys of an identity, or by primary key.
pub fn upsert(
    resource: impl Into<Resource>,
    input: impl Into<Map>,
    identity: Option<&str>,
    opts: impl Into<Opts>,
) -> Result<Record> {
    let resource = resource.into();
    let identity: Option<&Identity> = match identity {
        None => None,
        Some(name) => Some(resource.identity(name).ok_or_else(|| {
            AshError::new(ErrorKind::NoIdentityFound)
                .resource(resource)
                .with("identity", Atom::new(name))
        })?),
    };
    create(resource, input.into(), &opts.into(), &|changeset| {
        let keys = identity.map_or(resource.primary_key(), |identity| &identity.keys);
        match data_layer::upsert(resource, changeset, keys, identity)? {
            Upserted::Record(record) => Ok(record),
            Upserted::Skipped(existing) => existing()?
                .ok_or_else(|| AshError::framework("the upserted record can not be found")),
        }
    })
}
/// [`upsert`] for a record that was built with [`Record::build`].
pub fn upsert_record(
    record: Record,
    identity: Option<&str>,
    opts: impl Into<Opts>,
) -> Result<Record> {
    if record.state == RecordState::Loaded {
        return Ok(record);
    }
    upsert(record.resource, record_input(&record), identity, opts)
}

/// Updates attributes and relationships directly. The tenant defaults to the one the record was
/// read with.
pub fn update(record: &Record, input: impl Into<Map>, opts: impl Into<Opts>) -> Result<Record> {
    let (input, opts) = (input.into(), opts.into());
    let tenant = opts.tenant.clone().or_else(|| record.get_metadata("tenant").cloned());
    let changeset = change_attributes(Changeset::new(record), &input)
        .set_defaults(ActionType::Update, true)
        .set_tenant(tenant);
    let mut result = write(changeset, &input, &|changeset| {
        Ok(data_layer::update(changeset.resource, changeset)?)
    })?;
    if let Some(tenant) = opts.tenant {
        result.put_metadata("tenant", tenant);
    }
    Ok(result)
}

/// The attributes and relationships that are set in a record.
fn record_input(record: &Record) -> Map {
    let resource = record.resource;
    let is_input =
        |name: &Atom| resource.attribute(*name).is_some() || resource.relationship(*name).is_some();
    record
        .fields
        .iter()
        .filter(|(name, value)| !value.is_nil() && !value.is_not_loaded() && is_input(name))
        .map(|(name, value)| (*name, value.clone()))
        .collect()
}

type Write<'a> = &'a dyn Fn(&Changeset) -> Result<Record>;

fn create(resource: Resource, input: Map, opts: &Opts, create: Write<'_>) -> Result<Record> {
    let mut changeset = change_attributes(Changeset::new(resource), &input)
        .set_defaults(ActionType::Create, true)
        .set_tenant(opts.tenant.clone());
    if let Some(as_of) = &opts.as_of {
        changeset = changeset.as_of(as_of.clone());
    }
    if let Some(tenant) = &changeset.to_tenant
        && resource.multitenancy_strategy() == Some(MultitenancyStrategy::Attribute)
        && let Some(attribute) = resource.multitenancy_attribute()
    {
        let value = resource.parse_tenant_attribute(tenant);
        changeset = changeset.force_change_attribute(attribute, value);
    }
    let mut record = write(changeset, &input, create)?;
    if let Some(tenant) = &opts.tenant {
        record.put_metadata("tenant", tenant.clone());
    }
    put_write_as_of(&mut record.metadata, resource, opts.as_of.as_ref());
    Ok(record)
}
fn change_attributes(changeset: Changeset, input: &Map) -> Changeset {
    input.iter().fold(changeset, |changeset, (name, value)| {
        let attribute = name.as_text().and_then(|name| changeset.resource.attribute(name));
        match attribute {
            Some(_) if is_marker(value, "__skip__") => changeset,
            Some(attribute) if is_marker(value, "__keep_nil__") => {
                changeset.force_change_attribute(attribute.name, Value::Nil)
            }
            Some(attribute) => changeset.force_change_attribute(attribute.name, value.clone()),
            None => changeset,
        }
    })
}

/// Writes a record in between of the records it belongs to and the ones that belong to it.
fn write(mut changeset: Changeset, input: &Map, write: Write<'_>) -> Result<Record> {
    let resource = changeset.resource;
    let tenant = changeset.tenant.clone();
    let relationships: Vec<(&Arc<Relationship>, &Value)> = input
        .iter()
        .filter(|(_, value)| !is_marker(value, "__skip__"))
        .filter_map(|(name, value)| Some((resource.relationship(name.as_text()?)?, value)))
        .collect();

    let mut loaded: Vec<(Atom, Value)> = vec![];
    for (relationship, value) in &relationships {
        if relationship.type_ != RelationshipType::BelongsTo {
            continue;
        }
        let (related, key) = if value.is_nil() || is_marker(value, "__keep_nil__") {
            (Value::Nil, Value::Nil)
        } else {
            let related = seed_related(relationship.destination(), value, tenant.as_ref())?;
            let key = related.value(relationship.destination_attribute());
            (Value::from(related), key)
        };
        changeset = changeset.force_change_attribute(relationship.source_attribute(), key);
        loaded.push((relationship.name, related));
    }
    if let Some(error) = changeset.to_error() {
        return Err(error);
    }

    let mut record = write(&changeset.set_action_select())?;
    for (relationship, value) in relationships {
        let destination = relationship.destination();
        let key = record.value(relationship.source_attribute());
        let related_to_record = |value: &Value| {
            let field = relationship.destination_attribute();
            update_or_seed(destination, value, field, key.clone(), tenant.as_ref())
        };
        match relationship.type_ {
            RelationshipType::BelongsTo => {}
            RelationshipType::HasOne => {
                let related = match value {
                    Value::Nil => Value::Nil,
                    value => Value::from(related_to_record(value)?),
                };
                loaded.push((relationship.name, related));
            }
            RelationshipType::HasMany => {
                let related: Vec<Record> = value
                    .clone()
                    .wrap_list()
                    .iter()
                    .map(related_to_record)
                    .collect::<Result<_>>()?;
                loaded.push((relationship.name, Value::from(related)));
            }
            RelationshipType::ManyToMany => {
                let mut related = vec![];
                let mut joins = vec![];
                for value in value.clone().wrap_list() {
                    let record = seed_related(destination, &value, tenant.as_ref())?;
                    let join = Map::new()
                        .with(relationship.source_attribute_on_join_resource(), key.clone())
                        .with(
                            relationship.destination_attribute_on_join_resource(),
                            record.value(relationship.destination_attribute()),
                        );
                    joins.push(seed(relationship.through(), join, tenant_opts(tenant.as_ref()))?);
                    related.push(record);
                }
                loaded.push((relationship.name, Value::from(related)));
                if let Some(join_relationship) = relationship.join_relationship {
                    loaded.push((join_relationship, Value::from(joins)));
                }
            }
        }
    }
    for (name, value) in loaded {
        record.put(name, value);
    }
    Ok(record)
}
fn tenant_opts(tenant: Option<&Value>) -> Opts {
    Opts { tenant: tenant.cloned(), ..Default::default() }
}
fn seed_related(resource: Resource, value: &Value, tenant: Option<&Value>) -> Result<Record> {
    match value {
        Value::Record(record) if record.resource == resource => {
            // The tenant of a record that has one wins.
            let own = record.get_metadata("tenant").filter(|tenant| !tenant.is_nil());
            seed_record((**record).clone(), tenant_opts(own.or(tenant)))
        }
        value => seed(resource, related_input(resource, value)?, tenant_opts(tenant)),
    }
}
fn related_input(resource: Resource, value: &Value) -> Result<Map> {
    match value {
        Value::Map(input) => Ok((**input).clone()),
        Value::Keyword(input) => Ok(Map::from(&**input)),
        Value::Record(record) if record.resource == resource => Ok(record_input(record)),
        Value::Record(record) => Err(AshError::framework(format!(
            "Cannot seed {resource:?} with an input of type {:?}",
            record.resource
        ))),
        other => Err(AshError::framework(format!(
            "Cannot seed {resource:?} with an input of type {}",
            other.kind()
        ))),
    }
}
/// Points a record at the one that has it, creating it when necessary.
fn update_or_seed(
    resource: Resource,
    value: &Value,
    field: Atom,
    key: Value,
    tenant: Option<&Value>,
) -> Result<Record> {
    if let Value::Record(record) = value
        && record.resource == resource
        && record.state == RecordState::Loaded
    {
        let changeset = Changeset::new(&**record)
            .force_change_attribute(field, key)
            .set_tenant(tenant.cloned())
            .set_action_select();
        return Ok(data_layer::update(resource, &changeset)?);
    }
    seed(resource, related_input(resource, value)?.with(field, key), tenant_opts(tenant))
}
