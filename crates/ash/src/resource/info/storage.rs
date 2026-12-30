//! Which fields have stable storage.

use super::super::*;
use super::auto_types;
use crate::Expr;
use crate::types::{self, StorageStability};

/// The fields that only use stable storage, without looking at other resources.
pub(super) fn stable_storage_fields(resource: Resource) -> HashSet<Atom> {
    let mut known = HashMap::new();
    let names = (resource.attributes().iter().map(|a| a.name))
        .chain(resource.aggregates().iter().map(|a| a.name))
        .chain(resource.dsl.calculations.iter().map(|c| c.name));
    names.for_each(|name| _ = is_stable_field(resource, name, &mut known));
    known.into_iter().filter(|(_, stable)| *stable).map(|(name, _)| name).collect()
}

fn is_stable_field(resource: Resource, name: Atom, known: &mut HashMap<Atom, bool>) -> bool {
    if let Some(stable) = known.get(&name) {
        return *stable;
    }
    let stable = if let Some(attribute) = resource.attribute(name) {
        types::storage_stability(&attribute.type_, &attribute.constraints)
            == StorageStability::Stable
    } else if let Some(aggregate) = resource.aggregate(name) {
        matches!(aggregate.kind, AggregateKind::Count | AggregateKind::Exists)
    } else {
        // Not stable while it is checked, so that one that references itself is not stable.
        known.insert(name, false);
        let calculation = resource.def().calculations_by_name.get(&name);
        calculation
            .and_then(|c| auto_types::expression_of(c))
            .is_some_and(|expr| is_stable_expression(resource, &expr, known))
    };
    known.insert(name, stable);
    stable
}

fn is_stable_expression(resource: Resource, expr: &Expr, known: &mut HashMap<Atom, bool>) -> bool {
    !expr.any(&mut |node| match node {
        Expr::Ref(reference) => {
            !reference.relationship_path.is_empty()
                || !is_stable_field(resource, reference.name(), known)
        }
        Expr::Call(call) => {
            !call.relationship_path.is_empty() || call.name == "exists" || call.name == "parent"
        }
        Expr::Exists(_) | Expr::Parent(_) => true,
        _ => false,
    })
}
