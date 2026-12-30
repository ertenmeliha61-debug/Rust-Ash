//! Related records that are missing from the input (`on_missing`).

use super::matching::RelatedIndex;
use super::nested::supports_bulk;
use super::{Current, Manager, Match, Missing, shared_context};
use crate::api::BulkTarget;
use crate::gettext::error_message;
use crate::notifier::Notification;
use crate::opts::BulkTransaction;
use crate::resource::{BulkStrategy, RelationshipType};
use crate::{Atom, BulkResult, Changeset, Map, Opts, Record, Result, Value};

impl Manager<'_> {
    /// Follows the `on_missing` instructions. Records that stay related without being in the input
    /// are returned first in the current records.
    pub(super) fn remove_missing(
        &self,
        source: &Record,
        original: &[Record],
        index: &RelatedIndex<'_>,
        inputs: &[Value],
    ) -> Result<(Current, Vec<Notification>)> {
        // `on_match: :missing` treats the records in the input like the ones that are not.
        let missing: Vec<&Record> = if self.instructions.on_match == Match::Missing {
            original.iter().collect()
        } else {
            index.missing(inputs)
        };
        if self.instructions.on_missing == Missing::Ignore {
            // Later records are put in front, and the result is reversed.
            let records = missing.into_iter().rev().map(|record| (None, record.clone())).collect();
            return Ok((Current { records }, vec![]));
        }
        if missing.is_empty() {
            return Ok((Current::default(), vec![]));
        }
        let many_to_many = self.relationship.type_ == RelationshipType::ManyToMany;
        let notifications = match &self.instructions.on_missing {
            Missing::Ignore => vec![],
            Missing::Error => {
                let error = self.invalid(error_message("changes would destroy a record"));
                return Err(self.crumb(error, "destroy"));
            }
            Missing::Destroy(action) => {
                self.destroy_all(*action, &missing).map_err(|error| self.crumb(error, "destroy"))?
            }
            Missing::DestroyWithJoin { action, join_action } => {
                let destroy = || {
                    let mut joins = self.destroy_joins(*join_action, source, &missing)?;
                    let mut destroyed = self.destroy_all(*action, &missing)?;
                    if missing.len() == 1 {
                        joins.append(&mut destroyed);
                        return Ok(joins);
                    }
                    destroyed.append(&mut joins);
                    Ok(destroyed)
                };
                destroy().map_err(|error| self.crumb(error, "destroy"))?
            }
            Missing::Unrelate(None) => vec![],
            Missing::Unrelate(Some(action)) => {
                let result = if many_to_many {
                    self.destroy_joins(*action, source, &missing)
                } else {
                    self.unrelate_all(*action, &missing)
                };
                result.map_err(|error| self.crumb(error, "unrelate"))?
            }
        };
        Ok((Current::default(), notifications))
    }

    pub(super) fn bulk_opts(&self, relationship: &crate::resource::Relationship) -> Opts {
        Opts {
            skip_unknown_inputs: Some(crate::resource::Accept::All),
            return_notifications: Some(true),
            return_errors: Some(true),
            stop_on_error: Some(true),
            transaction: Some(BulkTransaction::None),
            ..self.nested_opts(relationship)
        }
    }
    /// The notifications of a bulk action, or its first error.
    pub(super) fn bulk_outcome(&self, action: &str, result: BulkResult) -> Result<BulkResult> {
        let outcome = if result.is_success() {
            Ok(result)
        } else {
            let error = result.errors.and_then(|errors| errors.into_iter().next());
            Err(error.unwrap_or_else(|| self.invalid(&format!("bulk {action} failed"))))
        };
        self.logged(action, outcome)
    }

    fn destroy_all(&self, action: Atom, records: &[&Record]) -> Result<Vec<Notification>> {
        if records.len() == 1 || !supports_bulk(self.relationship.destination()) {
            let mut all = vec![];
            for record in records {
                super::prepend(&mut all, self.destroy(&self.relationship, action, record)?);
            }
            return Ok(all);
        }
        let context = self.relationship.context.clone();
        let opts = self
            .bulk_opts(&self.relationship)
            .resource(self.relationship.destination())
            .strategy(&[BulkStrategy::Stream])
            .transform_changeset(move |changeset| changeset.set_context(context.clone()));
        let records = records.iter().map(|record| (*record).clone()).collect::<Vec<_>>();
        let result = crate::bulk_destroy(records, action, Map::new(), opts);
        Ok(self.bulk_outcome("destroy", result)?.notifications.unwrap_or_default())
    }

    /// Destroys the join records of several destinations at once.
    fn destroy_joins(
        &self,
        action: Atom,
        source: &Record,
        destinations: &[&Record],
    ) -> Result<Vec<Notification>> {
        let join = self.join_relationship()?;
        let query = self.join_query(&join, source, destinations);
        let context = shared_context(self.changeset).deep_merge(join.context.clone());
        let opts = self.bulk_opts(&join).context(context).strategy(&[
            BulkStrategy::Atomic,
            BulkStrategy::AtomicBatches,
            BulkStrategy::Stream,
        ]);
        let result = crate::bulk_destroy(query, action, Map::new(), opts);
        Ok(self.bulk_outcome("destroy", result)?.notifications.unwrap_or_default())
    }

    /// Clears the foreign key of several records.
    fn unrelate_all(&self, action: Atom, records: &[&Record]) -> Result<Vec<Notification>> {
        if records.len() == 1 || !supports_bulk(self.relationship.destination()) {
            let mut all = vec![];
            for record in records {
                super::prepend(&mut all, self.unrelate_destination(action, record)?);
            }
            return Ok(all);
        }
        let context = self.relationship.context.clone();
        let foreign_key =
            (!self.relationship.no_attributes).then(|| self.relationship.destination_attribute());
        let transform = move |changeset: Changeset| {
            let mut changeset = changeset.set_context(context.clone());
            changeset.private.unrelating = true;
            match foreign_key {
                Some(attribute) => changeset.force_change_attribute(attribute, Value::Nil),
                None => changeset,
            }
        };
        let opts = self
            .bulk_opts(&self.relationship)
            .resource(self.relationship.destination())
            .strategy(&[BulkStrategy::Stream])
            .transform_changeset(transform);
        let records = BulkTarget::Records(records.iter().map(|record| (*record).clone()).collect());
        let result = crate::bulk_update(records, action, Map::new(), opts);
        Ok(self.bulk_outcome("unrelate", result)?.notifications.unwrap_or_default())
    }
}
