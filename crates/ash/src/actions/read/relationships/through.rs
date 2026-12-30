//! Relationships that go through a path of other relationships.

use crate::filter::has_parent_expr;
use crate::resource::{Relationship, Resource};
use crate::{AshError, Atom, Result};
use std::sync::Arc;

use super::find_relationship;

/// One step on the way through a path.
#[derive(Clone)]
pub(super) struct Step {
    /// Joins one resource to the next.
    pub hop: Arc<Relationship>,
    /// The relationship whose options apply to the records that the hop arrives at.
    pub relationship: Arc<Relationship>,
}

/// The steps of a path. A many to many relationship takes two: its join relationship, and a hop
/// from the join resource to its destination.
pub(super) fn steps(resource: Resource, path: &[Atom]) -> Result<Vec<Step>> {
    let mut steps = vec![];
    collect(resource, path, &mut steps)?;
    Ok(steps)
}
fn collect(mut resource: Resource, path: &[Atom], steps: &mut Vec<Step>) -> Result<()> {
    for name in path {
        let relationship = find_relationship(resource, *name)?;
        if let Some(through) = &relationship.through_path {
            collect(resource, through, steps)?;
        } else if let Some(through) = relationship.through {
            // `parent(..)` in the filter refers to the source record, which is two steps back once
            // the join resource is a step of its own.
            if relationship.filter.as_ref().is_some_and(has_parent_expr) {
                return Err(AshError::framework(format!(
                    "The filter of many_to_many relationship `{name}` on {resource:?} uses \
                     `parent/1`, so it can't be a step in a through path."
                )));
            }
            let join = find_relationship(resource, join_name(&relationship)?)?;
            steps.push(Step { hop: join.clone(), relationship: join });
            let mut hop = Relationship::belongs_to(*name, relationship.destination());
            hop.source = through.get().name();
            hop.source_attribute = Some(relationship.destination_attribute_on_join_resource());
            hop.destination_attribute = relationship.destination_attribute;
            hop.domain = relationship.domain;
            steps.push(Step { hop: Arc::new(hop), relationship: relationship.clone() });
        } else {
            steps.push(Step { hop: relationship.clone(), relationship: relationship.clone() });
        }
        resource = relationship.destination();
    }
    Ok(())
}
pub(super) fn join_name(relationship: &Relationship) -> Result<Atom> {
    relationship
        .join_relationship
        .ok_or_else(|| AshError::framework(format!("{relationship:?} has no `join_relationship`")))
}

/// The relationship whose options apply to the records at the end of a `through` path.
pub(super) fn last_relationship(relationship: &Relationship) -> Result<Option<Arc<Relationship>>> {
    let Some(path) = &relationship.through_path else { return Ok(None) };
    Ok(steps(relationship.source(), path)?.pop().map(|step| step.relationship))
}

/// The resources that are read to load a relationship, from the source to the destination.
pub(super) fn resources(relationship: &Relationship) -> Result<Vec<Resource>> {
    let mut resources = vec![relationship.source()];
    if let Some(path) = &relationship.through_path {
        let steps = steps(relationship.source(), path)?;
        resources.extend(steps.iter().map(|step| step.hop.destination()));
    }
    resources.extend(relationship.through.map(|through| through.get()));
    resources.push(relationship.destination());
    Ok(resources)
}
