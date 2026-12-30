//! Following the `on_match` and `on_no_match` instructions for a single input.

use super::matching;
use super::nested::split_join_input;
use super::{Current, Manager, Match, NoMatch};
use crate::gettext::error_message;
use crate::notifier::Notification;
use crate::resource::RelationshipType;
use crate::{AshError, Atom, ErrorKind, Record, Result, Value};

impl Manager<'_> {
    /// Handles input that is about a record that is already related.
    pub(super) fn handle_match(
        &self,
        source: &Record,
        found: &Record,
        input: &Value,
        current: &mut Current,
        position: Option<usize>,
    ) -> Result<Vec<Notification>> {
        let many_to_many = self.relationship.type_ == RelationshipType::ManyToMany;
        match &self.instructions.on_match {
            Match::Error => {
                Err(self
                    .crumb(self.invalid(error_message("changes would update a record")), "update"))
            }
            Match::Ignore => {
                current.push(found.clone(), position);
                Ok(vec![])
            }
            // Missing records were dealt with before, and input that should not match never gets here.
            Match::Missing | Match::NoMatch => Ok(vec![]),
            Match::Destroy(action) if many_to_many => self
                .destroy_join(*action, source, found, "destroy")
                .map_err(|error| self.crumb(error, "destroy")),
            Match::Destroy(action) => {
                self.destroy_matched(*action, found).map_err(|error| self.crumb(error, "destroy"))
            }
            Match::DestroyWithJoin { action, join_action } => {
                let destroy = || {
                    let mut notifications =
                        self.destroy_join(*join_action, source, found, "destroy")?;
                    notifications.extend(self.destroy_matched(*action, found)?);
                    Ok(notifications)
                };
                destroy().map_err(|error| self.crumb(error, "destroy"))
            }
            Match::Unrelate(action) => {
                let notifications = match action {
                    Some(action) if many_to_many => {
                        self.destroy_join(*action, source, found, "unrelate")
                    }
                    Some(action) => self.unrelate_destination(*action, found),
                    None => Ok(vec![]),
                }
                .map_err(|error| self.crumb(error, "unrelate"))?;
                // The same record can be in the input more than once.
                let key = self.relationship.destination().primary_key();
                let same =
                    |record: &Record| key.iter().all(|name| record.get(*name) == found.get(*name));
                current.records.retain(|(_, record)| key.is_empty() || !same(record));
                Ok(notifications)
            }
            Match::Update(action) => {
                let (record, notifications) = self
                    .update_destination(*action, found, input, None)
                    .map_err(|error| self.crumb(error, "update"))?;
                current.push(record, position);
                Ok(notifications)
            }
            Match::UpdateWithJoin { action, join_action, join_keys } => {
                let (join_input, input) = split_join_input(input, join_keys);
                let (record, mut notifications) = match action {
                    Some(action) => self
                        .update_destination(*action, found, &input, None)
                        .map_err(|error| self.crumb(error, "update"))?,
                    None => (found.clone(), vec![]),
                };
                let join = self.join_relationship()?;
                let not_found =
                    || AshError::new(ErrorKind::NotFound).resource(self.relationship.through());
                let join_record = self.find_join(&join, source, &record)?.ok_or_else(not_found)?;
                let changeset =
                    self.nested_changeset(&join, &join_record, *join_action, join_input, false);
                let opts = crate::Opts::new().return_notifications(true);
                let updated = crate::update_returning_notifications(changeset, opts);
                let (_, new) =
                    self.logged("update", updated).map_err(|error| self.crumb(error, "update"))?;
                notifications.extend(new);
                current.push(record, position);
                Ok(notifications)
            }
        }
    }

    fn destroy_matched(&self, action: Atom, found: &Record) -> Result<Vec<Notification>> {
        self.destroy(&self.relationship, action, found)
            .map_err(|error| self.crumb(error, "destroy"))
    }

    /// Handles input that could neither be matched nor looked up.
    pub(super) fn handle_missing_record(
        &self,
        source: &Record,
        input: &Value,
        current: &mut Current,
        position: Option<usize>,
    ) -> Result<Vec<Notification>> {
        let given = matching::as_destination(input, &self.relationship);
        match &self.instructions.on_no_match {
            NoMatch::Ignore | NoMatch::Match => Ok(vec![]),
            NoMatch::Error => {
                // Changing or removing something requires that it exists.
                let expects_record = self.instructions.on_lookup.is_some()
                    || !matches!(
                        self.instructions.on_match,
                        Match::Ignore | Match::Error | Match::NoMatch | Match::Missing
                    );
                let error = if expects_record {
                    self.not_found(input)
                } else {
                    self.invalid(error_message("changes would create a new related record"))
                };
                Err(self.crumb(error, "create"))
            }
            NoMatch::Create(action) => {
                if let Some(created) = self.belongs_to_state("created") {
                    current.push(created, position);
                    return Ok(vec![]);
                }
                let (record, notifications) = match given {
                    Some(record) => (record.clone(), vec![]),
                    None => {
                        let foreign_key = source.value(self.relationship.source_attribute());
                        let foreign_key = (self.relationship.type_ != RelationshipType::BelongsTo)
                            .then_some(foreign_key);
                        self.create_destination(*action, input, foreign_key)
                            .map_err(|error| self.crumb(error, "create"))?
                    }
                };
                current.push(record, position);
                Ok(notifications)
            }
            NoMatch::CreateWithJoin { action, join_action, join_keys } => {
                let (join_input, input) = split_join_input(input, join_keys);
                let create = || {
                    let (record, mut notifications) = match given {
                        Some(record) => (record.clone(), vec![]),
                        None => self.create_destination(*action, &input, None)?,
                    };
                    let join_input = join_input.clone();
                    let new = self.create_join(*join_action, join_input, source, &record)?;
                    notifications.extend(new);
                    Ok((record, notifications))
                };
                let (record, notifications) =
                    create().map_err(|error| self.crumb(error, "create"))?;
                current.push(record, position);
                Ok(notifications)
            }
        }
    }
    pub(super) fn not_found(&self, input: &Value) -> AshError {
        AshError::new(ErrorKind::NotFound)
            .resource(self.relationship.destination())
            .with("primary_key", input.clone())
    }
}
