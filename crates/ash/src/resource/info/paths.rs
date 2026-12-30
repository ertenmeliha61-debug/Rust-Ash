//! Comparison of paths of relationships.

use super::super::*;

/// Whether `candidate` leads back from the destination of `relationship`.
pub(super) fn is_reverse(relationship: &Relationship, candidate: &Relationship) -> bool {
    let is_join = |r: &Relationship| r.type_ == RelationshipType::ManyToMany;
    relationship.source() == candidate.destination()
        && relationship.source_attribute == candidate.destination_attribute
        && relationship.destination_attribute == candidate.source_attribute
        && is_join(relationship) == is_join(candidate)
        && (!is_join(relationship)
            || (relationship.source_attribute_on_join_resource()
                == candidate.destination_attribute_on_join_resource()
                && relationship.destination_attribute_on_join_resource()
                    == candidate.source_attribute_on_join_resource()))
        && relationship.context.is_empty()
        && candidate.context.is_empty()
}

/// Whether two paths lead to the same records.
pub(super) fn synonymous_paths(
    left: Resource,
    candidate: &[Atom],
    search: &[Atom],
    right: Resource,
) -> bool {
    let ([candidate_first, candidate_rest @ ..], [first, rest @ ..]) = (candidate, search) else {
        return candidate.is_empty() && search.is_empty();
    };
    let (Some(relationship), Some(candidate_relationship)) =
        (left.relationship(*first), right.relationship(*candidate_first))
    else {
        return false;
    };
    if let Some(through) = &relationship.through_path {
        return synonymous_paths(left, candidate, &[through, rest].concat(), right);
    }
    if let Some(through) = &candidate_relationship.through_path {
        return synonymous_paths(left, &[through, candidate_rest].concat(), search, right);
    }
    let same = |candidate: Option<Atom>, search: Option<Atom>| match (candidate, search) {
        (Some(candidate), Some(search)) => synonymous_paths(left, &[candidate], &[search], left),
        _ => false,
    };
    match (relationship.type_, candidate_relationship.type_) {
        (RelationshipType::ManyToMany, RelationshipType::HasMany) => {
            same(relationship.join_relationship, Some(*candidate_first))
                && !candidate_rest.is_empty()
                && synonymous_paths(left, candidate_rest, rest, right)
        }
        (RelationshipType::HasMany, RelationshipType::ManyToMany) => {
            same(Some(relationship.name), candidate_relationship.join_relationship)
                && !rest.is_empty()
                && synonymous_paths(left, candidate_rest, rest, right)
        }
        _ => {
            let destination = relationship.destination();
            relates_equally(relationship, candidate_relationship)
                && synonymous_paths(destination, candidate_rest, rest, destination)
        }
    }
}

/// Whether two relationships select the same records.
fn relates_equally(left: &Relationship, right: &Relationship) -> bool {
    let is_join = |r: &Relationship| r.type_ == RelationshipType::ManyToMany;
    let same_manual = match (&left.manual, &right.manual) {
        (None, None) => true,
        (Some(left), Some(right)) => Arc::ptr_eq(left, right),
        _ => false,
    };
    left.source_attribute == right.source_attribute
        && left.destination_attribute == right.destination_attribute
        && is_join(left) == is_join(right)
        && (!is_join(left)
            || (left.source_attribute_on_join_resource()
                == right.source_attribute_on_join_resource()
                && left.destination_attribute_on_join_resource()
                    == right.destination_attribute_on_join_resource()))
        && left.destination() == right.destination()
        && same_manual
        && left.sort == right.sort
        && left.filter == right.filter
        && left.read_action == right.read_action
}
