//! Creating many related records at once (`bulk?: true`).

use super::matching::RelatedIndex;
use super::nested::{accepted_input, split_join_input, supports_bulk};
use super::{Current, Manager, NoMatch, fail_with, matching, prepend};
use crate::filter::has_parent_expr;
use crate::notifier::Notification;
use crate::process::is_rolled_back;
use crate::resource::{Relationship, RelationshipType};
use crate::{Atom, Changeset, Map, Opts, Record, Result, Value};

impl Manager<'_> {
    pub(super) fn creates_in_bulk(&self) -> bool {
        let creates = match self.instructions.on_no_match {
            NoMatch::Create(_) => self.relationship.type_ != RelationshipType::ManyToMany,
            NoMatch::CreateWithJoin { .. } => true,
            _ => false,
        };
        self.opts.bulk
            && creates
            && !self.relationship.filter.as_ref().is_some_and(has_parent_expr)
            && supports_bulk(self.relationship.destination())
    }

    /// Lookups and updates happen one by one, and before the creates, so that existing and new
    /// records keep their relative order. New records are created together.
    pub(super) fn manage_in_bulk(
        &self,
        source: &Record,
        index: &RelatedIndex<'_>,
        inputs: &[Value],
        current: &mut Current,
        notifications: &mut Vec<Notification>,
    ) -> Result<()> {
        let (mut creates, mut updates, mut lookups) = (vec![], vec![], vec![]);
        for (position, input) in inputs.iter().enumerate() {
            match self.find_match(index, input) {
                Some(found) => updates.push((position, input, found)),
                None if self.instructions.on_lookup.is_some() => lookups.push((position, input)),
                None => creates.push((position, input)),
            }
        }

        let mut errors = vec![];
        for (position, input) in lookups {
            let handled = self.handle_no_match(source, input, current, Some(position));
            match handled.map_err(|error| self.input_error(error, position)) {
                Ok(new) => prepend(notifications, new),
                Err(error) if is_rolled_back() => return Err(error),
                Err(error) => errors.push(error),
            }
        }
        fail_with(std::mem::take(&mut errors))?;
        for (position, input, found) in updates {
            let handled = self.handle_match(source, found, input, current, Some(position));
            match handled.map_err(|error| self.input_error(error, position)) {
                Ok(new) => prepend(notifications, new),
                Err(error) if is_rolled_back() => return Err(error),
                Err(error) => errors.push(error),
            }
        }
        fail_with(errors)?;

        match &self.instructions.on_no_match {
            NoMatch::Create(action) => {
                self.create_all(*action, source, creates, current, notifications)
            }
            NoMatch::CreateWithJoin { action, join_action, join_keys } => {
                let split = creates.into_iter().map(|(position, input)| {
                    let (join_input, rest) = split_join_input(input, join_keys);
                    (position, rest, join_input)
                });
                let split = split.collect::<Vec<_>>();
                self.create_all_with_joins(
                    (*action, *join_action),
                    source,
                    split,
                    current,
                    notifications,
                )
            }
            _ => Ok(()),
        }
    }

    fn create_all(
        &self,
        action: Atom,
        source: &Record,
        creates: Vec<(usize, &Value)>,
        current: &mut Current,
        notifications: &mut Vec<Notification>,
    ) -> Result<()> {
        // Records are related as they are.
        let mut inputs = vec![];
        for (position, input) in creates {
            match matching::as_destination(input, &self.relationship) {
                Some(record) => current.push(record.clone(), Some(position)),
                None => inputs.push((position, matching::to_map(input))),
            }
        }
        let foreign_key = (!self.relationship.no_attributes).then(|| {
            let value = source.value(self.relationship.source_attribute());
            (self.relationship.destination_attribute(), value)
        });
        let transform = move |changeset: Changeset| match &foreign_key {
            Some((attribute, value)) => changeset.force_change_attribute(*attribute, value.clone()),
            None => changeset,
        };
        let opts = self.bulk_opts(&self.relationship).transform_changeset(transform);
        for (position, record) in self.bulk_create(action, inputs, opts, notifications)? {
            current.push(record, Some(position));
        }
        Ok(())
    }

    /// Creates records of the destination, and returns them with the position of their input.
    fn bulk_create(
        &self,
        action: Atom,
        inputs: Vec<(usize, Map)>,
        opts: Opts,
        notifications: &mut Vec<Notification>,
    ) -> Result<Vec<(usize, Record)>> {
        let Some((first, _)) = inputs.first() else { return Ok(vec![]) };
        let first = *first;
        let destination = self.relationship.destination();
        let (positions, inputs): (Vec<usize>, Vec<Map>) = inputs
            .into_iter()
            .map(|(position, input)| (position, accepted_input(destination, action, input)))
            .unzip();
        let opts = self.with_context_of(&self.relationship, opts).return_records(true).sorted(true);
        let result = crate::bulk_create(inputs, destination, action, opts);
        let result =
            self.bulk_outcome("create", result).map_err(|error| self.input_error(error, first))?;
        prepend(notifications, result.notifications.unwrap_or_default());
        Ok(positions.into_iter().zip(result.records.unwrap_or_default()).collect())
    }
    fn with_context_of(&self, relationship: &Relationship, mut opts: Opts) -> Opts {
        let context = opts.context.take().unwrap_or_default();
        opts.context(context.deep_merge(relationship.context.clone()))
    }

    fn create_all_with_joins(
        &self,
        (action, join_action): (Atom, Atom),
        source: &Record,
        creates: Vec<(usize, Value, Map)>,
        current: &mut Current,
        notifications: &mut Vec<Notification>,
    ) -> Result<()> {
        // The records of the destination, with the input for their join records.
        let mut related: Vec<(usize, Record, Map)> = vec![];
        let (mut inputs, mut join_inputs) = (vec![], vec![]);
        for (position, input, join_input) in creates {
            match matching::as_destination(&input, &self.relationship) {
                Some(record) => related.push((position, record.clone(), join_input)),
                None => {
                    inputs.push((position, matching::to_map(&input)));
                    join_inputs.push(join_input);
                }
            }
        }
        let opts = self.bulk_opts(&self.relationship);
        let created = self.bulk_create(action, inputs, opts, notifications)?;
        related.extend(
            created.into_iter().zip(join_inputs).map(|((p, record), join)| (p, record, join)),
        );

        let through = self.relationship.through();
        if related.len() < 2 || !supports_bulk(through) {
            for (position, record, join_input) in related {
                let new = self
                    .create_join(join_action, join_input, source, &record)
                    .map_err(|error| self.crumb(error, "create"))?;
                prepend(notifications, new);
                current.push(record, Some(position));
            }
            return Ok(());
        }

        let join = self.join_relationship()?;
        let source_key = (
            self.relationship.source_attribute_on_join_resource(),
            source.value(self.relationship.source_attribute()),
        );
        let destination_key = self.relationship.destination_attribute();
        let destinations: Vec<Value> =
            related.iter().map(|(_, record, _)| record.value(destination_key)).collect();
        let destination_attribute = self.relationship.destination_attribute_on_join_resource();
        let transform = move |mut changeset: Changeset| {
            let index = changeset.private.bulk_create.map_or(0, |position| position.index);
            let (source_attribute, value) = &source_key;
            changeset = changeset.force_change_attribute(*source_attribute, value.clone());
            if let Some(value) = destinations.get(index) {
                changeset = changeset.force_change_attribute(destination_attribute, value.clone());
            }
            changeset
        };
        let opts = self.bulk_opts(&join).transform_changeset(transform);
        let opts = self.with_context_of(&join, opts).sorted(true);
        let inputs = related.iter_mut().map(|(_, _, join_input)| std::mem::take(join_input));
        let result = crate::bulk_create(inputs.collect::<Vec<_>>(), through, join_action, opts);
        let result = self
            .bulk_outcome("create", result)
            .map_err(|error| self.crumb(error, "create").at_path(&self.error_path()))?;
        prepend(notifications, result.notifications.unwrap_or_default());
        for (position, record, _) in related {
            current.push(record, Some(position));
        }
        Ok(())
    }
}
