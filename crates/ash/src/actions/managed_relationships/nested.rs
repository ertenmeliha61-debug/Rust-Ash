//! The actions on related records.

use super::{Manager, matching, shared_context};
use crate::changeset::{Initial, JoinParams};
use crate::notifier::Notification;
use crate::resource::{Accept, ActionType, Relationship};
use crate::{Atom, Changeset, Domain, Map, Opts, Record, Resource, Result, Value};

/// A record that was written, and the notifications about it.
type Written = (Record, Vec<Notification>);

impl Manager<'_> {
    pub(super) fn domain(&self, relationship: &Relationship) -> Option<Domain> {
        relationship
            .destination()
            .domain()
            .or_else(|| relationship.domain.map(|domain| domain.get()))
            .or(self.changeset.domain)
    }
    /// The options for actions on the destination of a relationship.
    pub(super) fn nested_opts(&self, relationship: &Relationship) -> Opts {
        let mut opts = Opts::new()
            .authorize(self.authorize)
            .context(shared_context(self.changeset))
            .skip_unknown_inputs(Accept::All);
        opts.actor = self.actor.clone();
        opts.tenant = self.changeset.tenant.clone();
        opts.domain = self.domain(relationship);
        opts.accessing_from = Some((relationship.source(), relationship.name));
        opts
    }
    /// Builds the changeset of an action on the destination of a relationship, which knows that it
    /// is accessed through the relationship.
    pub(super) fn nested_changeset(
        &self,
        relationship: &Relationship,
        initial: impl Into<Initial>,
        action: Atom,
        input: Map,
        unrelating: bool,
    ) -> Changeset {
        let mut changeset = Changeset::new(initial);
        changeset.private.accessing_from = Some((relationship.source(), relationship.name));
        changeset.private.unrelating = unrelating;
        let mut opts = self.nested_opts(relationship);
        if changeset.action_type == ActionType::Create {
            // The foreign key is only set afterwards.
            opts.require = Some(false);
        }
        Changeset::for_action(
            changeset.set_context(relationship.context.clone()),
            action,
            input,
            opts,
        )
    }
    fn run_opts(&self) -> Opts {
        Opts::new().return_notifications(true)
    }

    /// Creates a record of the destination.
    pub(super) fn create_destination(
        &self,
        action: Atom,
        input: &Value,
        foreign_key: Option<Value>,
    ) -> Result<Written> {
        let relationship = &self.relationship;
        let destination = relationship.destination();
        let input = accepted_input(destination, action, matching::to_map(input));
        let changeset = self.nested_changeset(relationship, destination, action, input, false);
        let changeset = match foreign_key {
            Some(value) => self.relate(changeset, value),
            None => changeset,
        };
        self.logged("create", crate::create_returning_notifications(changeset, self.run_opts()))
    }
    /// Points a record of the destination at the source.
    pub(super) fn relate(&self, changeset: Changeset, value: Value) -> Changeset {
        if self.relationship.no_attributes {
            return changeset;
        }
        changeset.force_change_attribute(self.relationship.destination_attribute(), value)
    }

    /// Updates a record of the destination. Input that is a record of the destination is updated
    /// itself, without any input.
    pub(super) fn update_destination(
        &self,
        action: Atom,
        found: &Record,
        input: &Value,
        foreign_key: Option<Value>,
    ) -> Result<Written> {
        let relationship = &self.relationship;
        let (record, input) = match matching::as_destination(input, relationship) {
            Some(given) => (given, Map::new()),
            None => (found, matching::to_map(input)),
        };
        let input = accepted_input(relationship.destination(), action, input);
        let changeset = self.nested_changeset(relationship, record, action, input, false);
        let changeset = match foreign_key {
            Some(value) => self.relate(changeset, value),
            None => changeset,
        };
        self.logged("update", crate::update_returning_notifications(changeset, self.run_opts()))
    }

    /// Clears the foreign key of a record of the destination.
    pub(super) fn unrelate_destination(
        &self,
        action: Atom,
        record: &Record,
    ) -> Result<Vec<Notification>> {
        let changeset = self.nested_changeset(&self.relationship, record, action, Map::new(), true);
        let changeset = self.relate(changeset, Value::Nil);
        let result = crate::update_returning_notifications(changeset, self.run_opts());
        self.logged("update", result.map(|(_, notifications)| notifications))
            .map_err(|error| self.crumb(error, "unrelate"))
    }

    /// Destroys a record that a relationship leads to.
    pub(super) fn destroy(
        &self,
        relationship: &Relationship,
        action: Atom,
        record: &Record,
    ) -> Result<Vec<Notification>> {
        let changeset = self.nested_changeset(relationship, record, action, Map::new(), false);
        let result = crate::destroy_returning_notifications(changeset, self.run_opts());
        self.logged("destroy", result.map(|(_, notifications)| notifications))
    }

    /// The changeset that relates a source to a destination through a new join record.
    pub(super) fn join_changeset(
        &self,
        action: Atom,
        input: Map,
        source: &Record,
        destination: Option<&Record>,
    ) -> Result<Changeset> {
        let join = self.join_relationship()?;
        let resource = self.relationship.through();
        let changeset = self.nested_changeset(&join, resource, action, input, false);
        Ok(self.set_join_keys(
            changeset,
            source.value(self.relationship.source_attribute()),
            destination.map(|d| d.value(self.relationship.destination_attribute())),
        ))
    }
    pub(super) fn set_join_keys(
        &self,
        mut changeset: Changeset,
        source: Value,
        destination: Option<Value>,
    ) -> Changeset {
        let relationship = &self.relationship;
        let to_source = relationship.source_attribute_on_join_resource();
        changeset = changeset.force_change_attribute(to_source, source);
        if let Some(destination) = destination {
            let to_destination = relationship.destination_attribute_on_join_resource();
            changeset = changeset.force_change_attribute(to_destination, destination);
        }
        changeset
    }
    pub(super) fn create_join(
        &self,
        action: Atom,
        input: Map,
        source: &Record,
        destination: &Record,
    ) -> Result<Vec<Notification>> {
        let changeset = self.join_changeset(action, input, source, Some(destination))?;
        let result = crate::create_returning_notifications(changeset, self.run_opts());
        self.logged("create", result.map(|(_, notifications)| notifications))
    }

    /// The query for the join records between a source and destinations.
    pub(super) fn join_query(
        &self,
        join: &Relationship,
        source: &Record,
        destinations: &[&Record],
    ) -> crate::Query {
        use crate::Expr;
        let relationship = &self.relationship;
        let mut query = crate::Query::new(relationship.through());
        query.private.accessing_from = Some((join.source(), join.name));
        let to_source = Expr::field(relationship.source_attribute_on_join_resource());
        query = query.filter(to_source.eq(source.value(relationship.source_attribute())));
        let to_destination = Expr::field(relationship.destination_attribute_on_join_resource());
        let key = relationship.destination_attribute();
        query = query.filter(match destinations {
            [destination] => to_destination.eq(destination.value(key)),
            many => to_destination.is_in(Value::list(many.iter().map(|d| d.value(key)))),
        });
        query.set_tenant(self.changeset.tenant.clone()).set_context(join.context.clone())
    }
    /// The join record between a source and a destination.
    pub(super) fn find_join(
        &self,
        join: &Relationship,
        source: &Record,
        destination: &Record,
    ) -> Result<Option<Record>> {
        let query = self.join_query(join, source, &[destination]).limit(1);
        let mut opts =
            Opts::new().authorize(self.authorize).context(shared_context(self.changeset));
        opts.actor = self.actor.clone();
        opts.domain = self.domain(join);
        self.logged("read", crate::read_one(query, opts))
            .map_err(|error| self.crumb(error, "lookup"))
    }
    /// Destroys the join record between a source and a destination. `what` that does is part of errors.
    pub(super) fn destroy_join(
        &self,
        action: Atom,
        source: &Record,
        destination: &Record,
        what: &str,
    ) -> Result<Vec<Notification>> {
        let join = self.join_relationship()?;
        match self.find_join(&join, source, destination)? {
            Some(record) => {
                self.destroy(&join, action, &record).map_err(|error| self.crumb(error, what))
            }
            None => Ok(vec![]),
        }
    }
}

/// The part of the input that an action takes.
pub(super) fn accepted_input(resource: Resource, action: Atom, input: Map) -> Map {
    let names = resource.action_inputs(action);
    let accepted = |key: &Value| {
        key.as_text().is_some_and(|key| names.iter().any(|name| name.as_str() == key))
    };
    Map(input.0.into_iter().filter(|(key, _)| accepted(key)).collect())
}

/// Splits the input into what goes to the join record and what goes to the destination. Records
/// carry the former in their metadata, as `join_keys`.
pub(super) fn split_join_input(input: &Value, keys: &JoinParams) -> (Map, Value) {
    if let Value::Record(record) = input {
        let join = record.get_metadata("join_keys").and_then(Value::as_map);
        return (join.cloned().unwrap_or_default(), input.clone());
    }
    let map = matching::to_map(input);
    match keys {
        JoinParams::None => (Map::new(), map.into()),
        JoinParams::All => (map, Map::new().into()),
        JoinParams::Keys(names) => {
            let (join, rest) = map.0.into_iter().partition(|(key, _)| {
                key.as_text().is_some_and(|key| names.iter().any(|name| name.as_str() == key))
            });
            (Map(join), Map(rest).into())
        }
    }
}
/// Whether records of this resource can be created and destroyed many at a time.
pub(super) fn supports_bulk(resource: Resource) -> bool {
    crate::data_layer::can(resource, crate::data_layer::Feature::BulkCreate)
}
