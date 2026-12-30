//! Looking up existing records to relate (`on_lookup`).

use super::nested::split_join_input;
use super::{Current, Lookup, Manager, matching, shared_context};
use crate::actions::read::related_authorization::{trusted_filter, trusted_sort};
use crate::actions::read::relationships::resolve_parent_in_filter;
use crate::expr::{TemplateOpts, fill_template};
use crate::filter::has_parent_expr;
use crate::notifier::Notification;
use crate::resource::{ActionType, RelationshipType};
use crate::sort::SortInput;
use crate::value::NotLoadedType;
use crate::{Changeset, Expr, Filter, Map, Opts, Query, Record, Result, Value};

impl Manager<'_> {
    /// Handles input that is not about a related record.
    pub(super) fn handle_no_match(
        &self,
        source: &Record,
        input: &Value,
        current: &mut Current,
        position: Option<usize>,
    ) -> Result<Vec<Notification>> {
        let Some(lookup) = &self.instructions.on_lookup else {
            return self.handle_missing_record(source, input, current, position);
        };
        // A belongs_to relationship was looked up before the action.
        if let Some(found) = self.belongs_to_state("found") {
            let (record, notifications) = match (lookup.update, lookup.action) {
                (true, action) if self.relationship.type_ == RelationshipType::BelongsTo => {
                    let action = match action {
                        Some(action) => action,
                        None => {
                            let destination = self.relationship.destination();
                            destination.require_primary_action(ActionType::Update)?.name
                        }
                    };
                    self.update_destination(action, &found, input, None)
                        .map_err(|error| self.crumb(error, "update"))?
                }
                _ => (found, vec![]),
            };
            current.push(record, position);
            return Ok(notifications);
        }
        match self.look_up(source, lookup, input)? {
            Some(found) => self.relate_found(source, lookup, input, &found, current, position),
            None => self.handle_missing_record(source, input, current, position),
        }
    }

    fn look_up(&self, source: &Record, lookup: &Lookup, input: &Value) -> Result<Option<Record>> {
        let destination = self.relationship.destination();
        // Values are cast here, so nested input can not turn into a filter of its own.
        let Ok(keys) = crate::filter::get_filter(destination, input) else { return Ok(None) };
        if let Some(record) = matching::as_destination(input, &self.relationship) {
            return Ok(Some(record.clone()));
        }
        let found = self.lookup_source(source, lookup, input).and_then(|source| {
            let query = self.lookup_query(lookup, keys, &source);
            crate::read_one(query, ())
        });
        self.logged("read", found).map_err(|error| self.crumb(error, "lookup"))
    }

    /// Finds a record of the destination by its keys, as far as the relationship allows it.
    pub(super) fn lookup_query(&self, lookup: &Lookup, keys: Map, source: &Record) -> Query {
        let relationship = &self.relationship;
        let mut opts =
            Opts::new().authorize(self.authorize).context(shared_context(self.changeset));
        opts.actor = self.actor.clone();
        opts.tenant = self.changeset.tenant.clone();
        opts.domain = self.domain(relationship);
        let mut query =
            Query::new(relationship.destination()).for_read(lookup.read_action, Map::new(), opts);
        if let Some(filter) = &lookup.filter {
            query = query.filter(filter.clone());
        }
        for (key, value) in keys {
            if let Some(field) = key.as_atom() {
                query = query.filter(Expr::field(field).eq(value));
            }
        }
        query = self.filter_related(query, source);
        if let Some(sort) = &relationship.sort {
            query = match trusted_sort(relationship.destination(), sort) {
                Ok(sort) => query.sort_first(SortInput::from(&sort)),
                Err(error) => query.add_error(error),
            };
        }
        query.set_context(relationship.context.clone()).limit(1)
    }

    /// Applies the filter of the relationship. The query has no parent, so `parent(..)` is replaced
    /// by the values of the source. The lookup fails when one is not available: it must not match
    /// more records than the relationship allows.
    fn filter_related(&self, query: Query, source: &Record) -> Query {
        let Some(filter) = &self.relationship.filter else { return query };
        let arguments = Map::new();
        let template = TemplateOpts {
            actor: self.actor.as_ref(),
            tenant: query.to_tenant.as_ref(),
            args: Some(&arguments),
            context: Some(&query.context),
            ..Default::default()
        };
        let (source_resource, destination) =
            (self.relationship.source(), self.relationship.destination());
        let resolved = fill_template(filter, &template).and_then(|filter| {
            let filter = trusted_filter(destination, &filter, &[source_resource]);
            if !has_parent_expr(&filter) {
                return Ok(filter);
            }
            let filter = Filter { resource: destination, expression: Some(filter) };
            let resolved = resolve_parent_in_filter(&filter, source, source_resource)?;
            Ok(resolved.expression.unwrap_or(Expr::Value(Value::Bool(true))))
        });
        match resolved {
            Ok(filter) if !has_parent_expr(&filter) => query.filter(filter),
            _ => query.add_error(self.invalid(
                "cannot be managed with `manage_relationship` because its filter references a `parent(...)` value that is not available on the source record",
            )),
        }
    }

    /// The record that `parent(..)` refers to. The filter of a many to many relationship can refer to
    /// the join record, which does not exist yet, so one with the values that it will get takes its
    /// place.
    fn lookup_source(&self, source: &Record, lookup: &Lookup, input: &Value) -> Result<Record> {
        let relationship = &self.relationship;
        let needs_join = relationship.type_ == RelationshipType::ManyToMany
            && relationship.filter.as_ref().is_some_and(has_parent_expr);
        let (Some(action), Some(join), true) =
            (lookup.action, relationship.join_relationship, needs_join)
        else {
            return Ok(source.clone());
        };
        let (join_input, _) = split_join_input(input, &lookup.join_keys);
        let changeset = self.join_changeset(action, join_input, source, None)?;
        let changeset = crate::actions::writing::set_tenant_attribute(changeset);
        Ok(source.clone().with(join, before_write(&changeset)))
    }

    fn relate_found(
        &self,
        source: &Record,
        lookup: &Lookup,
        input: &Value,
        found: &Record,
        current: &mut Current,
        position: Option<usize>,
    ) -> Result<Vec<Notification>> {
        match (self.relationship.type_, lookup.action) {
            (RelationshipType::BelongsTo, _) | (_, None) => {
                current.push(found.clone(), position);
                Ok(vec![])
            }
            (RelationshipType::ManyToMany, Some(action)) => {
                let (join_input, input) = split_join_input(input, &lookup.join_keys);
                let mut notifications = self
                    .create_join(action, join_input, source, found)
                    .map_err(|error| self.crumb(error, "create"))?;
                if lookup.update {
                    let mut new = self
                        .handle_match(source, found, &input, current, position)
                        .map_err(|error| self.crumb(error, "update"))?;
                    new.append(&mut notifications);
                    return Ok(new);
                }
                current.push(found.clone(), position);
                Ok(notifications)
            }
            (_, Some(action)) => {
                let foreign_key = source.value(self.relationship.source_attribute());
                let (record, notifications) = self
                    .update_destination(action, found, input, Some(foreign_key))
                    .map_err(|error| self.crumb(error, "update"))?;
                current.push(record, position);
                Ok(notifications)
            }
        }
    }
}

/// The record that a changeset will write, as far as it is known before the write. In a create,
/// attributes without a value stay not loaded.
pub(super) fn before_write(changeset: &Changeset) -> Record {
    let resource = changeset.resource;
    let mut record = changeset.data_record().cloned().unwrap_or_else(|| Record::new(resource));
    for attribute in resource.attributes() {
        let name = attribute.name;
        if let Some(value) = changeset.attributes.get(&name) {
            record.put(name, value.clone());
        } else if changeset.action_type == ActionType::Create {
            let kind = NotLoadedType::Attribute;
            record.put(name, crate::actions::helpers::not_loaded(resource, name, kind));
        }
    }
    record
}
