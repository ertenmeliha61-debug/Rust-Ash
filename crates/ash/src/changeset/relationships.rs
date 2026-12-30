//! Collecting the input for managed relationships. It is applied when the action runs.

use super::attributes::indexed_values;
use super::*;
use crate::actions::managed_relationships::identifying_keys;
use crate::config::{self, LogLevel};
use crate::gettext::error_message;
use crate::resource::{Relationship, RelationshipType};
use crate::{DomainRef, ErrorKind, Opts, Query, types};

impl Changeset {
    /// Creates, updates, relates, unrelates or destroys related records when the action runs, so
    /// that they match the input. What happens is decided by the options, see [`ManageOpts`].
    ///
    /// The input is a list of maps, of records, or of values of the primary key. To-one
    /// relationships take a single one.
    pub fn manage_relationship(
        self,
        relationship: impl Into<Atom>,
        input: impl Into<ManagedInput>,
        opts: impl Into<ManageOpts>,
    ) -> Self {
        let (name, opts) = (relationship.into(), opts.into());
        let ManagedInput(input) = input.into();
        // Forms send an empty string for nothing.
        let input = if input == Value::str("") { Value::Nil } else { input };
        if opts == ManageOpts::default() {
            config::log(
                LogLevel::Warn,
                "Calling `manage_relationship` without any options will not do anything",
            );
        }
        let changeset = if opts.ignore { self } else { self.dirty_hook("manage_relationships") };
        let mut opts = opts.expand_type();

        let Some(relationship) = changeset.resource.relationship(name) else {
            let error = AshError::new(ErrorKind::NoSuchRelationship)
                .resource(changeset.resource)
                .with("relationship", name);
            return changeset.add_error(error);
        };
        let invalid = |message: &str| {
            AshError::new(ErrorKind::InvalidRelationship)
                .with("relationship", name)
                .message(message)
        };
        if !relationship.writable {
            return changeset.add_error(invalid(error_message("relationship is not editable")));
        }
        if relationship.manual.is_some() {
            return changeset
                .add_error(invalid(error_message("cannot manage a manual relationship")));
        }
        if !relationship.is_many() && input.as_list().is_some_and(|items| items.len() > 1) {
            return changeset.add_error(invalid(&format!(
                "cannot manage a {} relationship with a list of records",
                relationship.type_.as_str()
            )));
        }
        let destination = relationship.destination();
        if opts.eager_validate && opts.eager_validate_with.is_none() {
            if !opts.meta.is_empty() {
                opts.inputs_was_list.get_or_insert(matches!(input, Value::List(_)));
            }
            opts.eager_validate_with = destination.domain().map(DomainRef::from);
            if opts.eager_validate_with.is_none() {
                return changeset.add_error(AshError::framework(format!(
                    "Cannot use `eager_validate?: true` because {destination:?} does not have a \
                     domain configured. Use `eager_validate_with: YourDomain` instead."
                )));
            }
        }

        let items = match &input {
            // Forms send lists as maps with an index as key.
            Value::Map(map) if relationship.is_many() => {
                indexed_values(map).unwrap_or_else(|| vec![input.clone()])
            }
            _ => input.wrap_list(),
        };
        let key = opts.value_is_key.or_else(|| match destination.primary_key() {
            [key] => Some(*key),
            _ => None,
        });
        let value_is_key = opts.value_is_key.is_some();
        let items: Vec<Value> = items
            .into_iter()
            .enumerate()
            .map(|(index, item)| {
                let has_fields = matches!(
                    item,
                    Value::Map(_) | Value::Keyword(_) | Value::Record(_) | Value::Struct(_)
                );
                let item = match key {
                    Some(key) if value_is_key || !has_fields => {
                        Value::map(Map::new().with(key, item))
                    }
                    _ => item,
                };
                match opts.order_is_key {
                    Some(order) => with_field(item, order, index.into()),
                    None => item,
                }
            })
            .collect();
        let is_foreign =
            |item: &Value| item.as_record().is_some_and(|record| record.resource != destination);
        if items.iter().any(is_foreign) {
            let message = error_message("cannot provide structs that don't match the destination");
            return changeset.add_error(invalid(message));
        }

        let eager = opts.eager_validate_with.map(|domain| {
            let path = opts.error_path.clone().unwrap_or_else(|| {
                vec![opts.meta.get_atom("id").cloned().unwrap_or(Value::Atom(name))]
            });
            let result = changeset.eager_validate_input(relationship, &items, domain.get(), &opts);
            result.map_err(|error| error.at_path(&path))
        });
        let mut changeset = changeset;
        changeset.relationships.entry(name).or_default().push((items, opts));
        match eager {
            Some(Err(error)) => changeset.add_error(error),
            _ => changeset,
        }
    }

    /// Checks that every input refers to a record that exists.
    fn eager_validate_input(
        &self,
        relationship: &Relationship,
        items: &[Value],
        domain: Domain,
        opts: &ManageOpts,
    ) -> Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        let destination = relationship.destination();
        let keys = identifying_keys(relationship, opts)?;
        // Records that are related to this one do not have to repeat the foreign key.
        let foreign_key =
            matches!(relationship.type_, RelationshipType::HasMany | RelationshipType::HasOne)
                .then(|| relationship.destination_attribute());
        let source_value = self.fetch_data(relationship.source_attribute()).unwrap_or(Value::Nil);
        let value_of = |item: &Value, field: Atom| {
            if foreign_key == Some(field) {
                return Some(source_value.clone());
            }
            let attribute = destination.attribute(field)?;
            let value = item.get_field(field)?.clone();
            types::cast_input(&attribute.type_, value, &attribute.constraints).ok()
        };

        let conditions = items.iter().filter_map(|item| {
            let key = keys.iter().find(|key| {
                key.iter().any(|field| foreign_key != Some(*field))
                    && key.iter().all(|field| value_of(item, *field).is_some())
            })?;
            key.iter()
                .map(|field| {
                    let reference = Expr::field(*field);
                    let value = value_of(item, *field).unwrap_or_default();
                    if foreign_key == Some(*field) {
                        let unrelated = Expr::call("is_nil", vec![reference.clone()]);
                        unrelated.or(reference.eq(value))
                    } else {
                        reference.eq(value)
                    }
                })
                .reduce(Expr::and)
        });
        let results = match conditions.reduce(Expr::or) {
            None => vec![],
            Some(search) => {
                let action = match relationship.read_action {
                    Some(action) => action,
                    None => destination.require_primary_action(ActionType::Read)?.name,
                };
                let mut read = Opts::new().domain(domain);
                read.actor = self.private.actor.clone();
                read.authorize = self.private.authorize;
                read.tenant = self.tenant.clone();
                let query = Query::new(destination)
                    .for_read(action, relationship.read_action_arguments.clone(), read)
                    .limit(items.len())
                    .filter(search);
                crate::read(query, ())?.into_records()
            }
        };
        let exists = |item: &Value| {
            results.iter().any(|record| {
                keys.iter().any(|key| {
                    key.iter().all(|field| {
                        let Some(attribute) = destination.attribute(*field) else {
                            return false;
                        };
                        value_of(item, *field).is_some_and(|value| {
                            types::equal(
                                &attribute.type_,
                                &value,
                                &record.value(*field),
                                &attribute.constraints,
                            )
                        })
                    })
                })
            })
        };
        let Some(missing) = items.iter().find(|item| !exists(item)) else {
            return Ok(());
        };
        let key = keys.iter().find_map(|key| {
            key.iter()
                .map(|field| Some((Value::Atom(*field), missing.get_field(*field)?.clone())))
                .collect::<Option<Map>>()
        });
        Err(AshError::new(ErrorKind::NotFound)
            .resource(destination)
            .with("primary_key", key.map(Value::map)))
    }
}

/// Sets a field of a map, keyword list or record.
fn with_field(item: Value, name: Atom, value: Value) -> Value {
    match item {
        Value::Map(map) => Arc::unwrap_or_clone(map).with(name, value).into(),
        Value::Keyword(keyword) => Arc::unwrap_or_clone(keyword).with(name, value).into(),
        Value::Record(record) => Arc::unwrap_or_clone(record).with(name, value).into(),
        other => other,
    }
}
