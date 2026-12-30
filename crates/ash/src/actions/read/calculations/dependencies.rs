//! The names of things that are only loaded because a calculation needs them.
//!
//! The name of a dependency is `{:__calc_dep__, [{target, name, load}, ...]}`. Each entry says for
//! which calculation it was loaded, by the name and field of that calculation, and where that
//! calculation expects to find it.

use crate::load::{LoadItem, LoadStatement};
use crate::query::QueryCalculation;
use crate::types::RewriteTarget;
use crate::value::Union;
use crate::{Atom, Map, Query, Record, Value, atom};
use std::collections::HashSet;
use std::sync::Arc;

/// One use of a dependency.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Usage {
    pub target: RewriteTarget,
    pub calc_name: Value,
    pub calc_load: Option<Atom>,
}
impl Usage {
    fn to_value(&self) -> Value {
        let target = match &self.target {
            RewriteTarget::Relationship(name) => Value::tuple([atom!("rel"), *name]),
            RewriteTarget::Calculation { name, load } => {
                Value::tuple([atom!("calc").into(), name.clone(), Value::from(*load)])
            }
            RewriteTarget::Aggregate { name, load } => {
                Value::tuple([atom!("agg").into(), name.clone(), Value::from(*load)])
            }
        };
        Value::tuple([target, self.calc_name.clone(), Value::from(self.calc_load)])
    }
    fn from_value(value: &Value) -> Option<Self> {
        let [target, calc_name, calc_load] = value.as_tuple()? else { return None };
        let target = match target.as_tuple()? {
            [_, Value::Atom(name)] => RewriteTarget::Relationship(*name),
            [Value::Atom(kind), name, load] if *kind == "calc" => {
                RewriteTarget::Calculation { name: name.clone(), load: load.as_atom() }
            }
            [_, name, load] => {
                RewriteTarget::Aggregate { name: name.clone(), load: load.as_atom() }
            }
            _ => return None,
        };
        Some(Usage { target, calc_name: calc_name.clone(), calc_load: calc_load.as_atom() })
    }
    /// Whether this is a use by the given calculation.
    pub fn is_for(&self, calculation: &QueryCalculation) -> bool {
        self.calc_name == calculation.name && self.calc_load == calculation.load
    }
}

pub(super) fn name(usages: &[Usage]) -> Value {
    Value::tuple([
        Value::Atom(atom!("__calc_dep__")),
        Value::list(usages.iter().map(Usage::to_value)),
    ])
}
/// The uses of a dependency, or `None` when the name is not the one of a dependency.
pub(super) fn usages(name: &Value) -> Option<Vec<Usage>> {
    match name.as_tuple()? {
        [Value::Atom(tag), Value::List(usages)] if *tag == "__calc_dep__" => {
            Some(usages.iter().filter_map(Usage::from_value).collect())
        }
        _ => None,
    }
}
pub(in crate::actions::read) fn is_dependency(name: &Value) -> bool {
    matches!(name.as_tuple(), Some([Value::Atom(tag), _]) if *tag == "__calc_dep__")
}

/// The calculations of a record without the ones that only exist as dependencies.
pub fn without_dependencies(calculations: &Map) -> Map {
    let is_internal = |name: &Value| {
        is_dependency(name)
            || matches!(name.as_tuple(), Some([Value::Atom(tag), _]) if *tag == "__ash_runtime_sort__")
    };
    calculations.iter().filter(|(name, _)| !is_internal(name)).collect()
}

// -------------------------------------------------------------------------------------- Removal

type Names = HashSet<Value>;

/// Removes what a read loaded for its calculations, so that it only returns what it was asked for.
///
/// A read removes what it added itself: the names in `query`, which ran, but not in `requested`,
/// which it was given. What it was given under such a name is the dependency of a calculation in
/// the read that built the query, which removes it once that calculation ran.
pub(in crate::actions::read) fn remove_dependencies(
    mut records: Vec<Record>,
    query: &Query,
    requested: &Query,
) -> Vec<Record> {
    let own: Names = &own_names(query) - &own_names(requested);
    if !own.is_empty() {
        for record in &mut records {
            drop_from_record(record, &own, false);
        }
    }

    // The ones that were added to the queries of relationships, and to what is loaded through
    // values, are on the related records and on those values.
    let mut slots: Vec<(super::super::fields::Slot<'_>, Names)> = vec![];
    use super::super::fields::Slot;
    let new_names = |load: Names, requested: Names| &load - &requested;
    for (relationship, related) in &query.load {
        let Some(related) = related else { continue };
        let given = requested.load.get(relationship).and_then(|r| r.as_deref());
        let given = given.map(query_names).unwrap_or_default();
        slots.push((Slot::Field(*relationship), new_names(query_names(related), given)));
    }
    let statement_names = |load: Option<&LoadStatement>| load.map(load_names).unwrap_or_default();
    for (attribute, load) in &query.load_through.attribute {
        let given = statement_names(requested.load_through.attribute.get(attribute));
        slots.push((Slot::Field(*attribute), new_names(load_names(load), given)));
    }
    for (name, load) in &query.load_through.calculation {
        let given = statement_names(requested.load_through.calculation.get(name));
        let slot = query.calculations.get(name).map_or(Slot::Calculation(name), Slot::of);
        slots.push((slot, new_names(load_names(load), given)));
    }
    for (name, load) in &query.load_through.aggregate {
        let given = statement_names(requested.load_through.aggregate.get(name));
        let slot = query.aggregates.get(name).map_or(Slot::Aggregate(name), Slot::of_aggregate);
        slots.push((slot, new_names(load_names(load), given)));
    }
    slots.retain(|(_, names)| !names.is_empty());
    if !slots.is_empty() {
        for record in &mut records {
            for (slot, names) in &slots {
                if let Some(value) = slot.get_mut(record) {
                    drop_from_value(value, names);
                }
            }
        }
    }
    records
}

fn own_names(query: &Query) -> Names {
    let names = query.calculations.keys().chain(query.aggregates.keys());
    names.filter(|name| is_dependency(name)).cloned().collect()
}
/// Every name of a dependency in a query, at any depth.
fn query_names(query: &Query) -> Names {
    let mut names = own_names(query);
    for related in query.load.values().flatten() {
        names.extend(query_names(related));
    }
    let through = &query.load_through;
    for load in through.attribute.values() {
        names.extend(load_names(load));
    }
    for load in through.calculation.values().chain(through.aggregate.values()) {
        names.extend(load_names(load));
    }
    names
}
fn load_names(load: &LoadStatement) -> Names {
    let mut names = Names::new();
    for item in load.iter() {
        match item {
            LoadItem::Field { nested, query, .. } => {
                names.extend(load_names(nested));
                names.extend(query.as_deref().map(query_names).unwrap_or_default());
            }
            LoadItem::Calculation(calculation, nested) => {
                names.extend(Some(&calculation.name).filter(|name| is_dependency(name)).cloned());
                names.extend(load_names(nested));
            }
            LoadItem::Aggregate(aggregate) => {
                names.extend(Some(&aggregate.name).filter(|name| is_dependency(name)).cloned());
            }
            LoadItem::All => {}
        }
    }
    names
}

fn drop_from_record(record: &mut Record, names: &Names, deep: bool) {
    record.calculations.0.retain(|name, _| !names.contains(name));
    record.aggregates.0.retain(|name, _| !names.contains(name));
    if deep {
        record.fields.values_mut().for_each(|value| drop_from_value(value, names));
        record.calculations.0.values_mut().for_each(|value| drop_from_value(value, names));
        record.aggregates.0.values_mut().for_each(|value| drop_from_value(value, names));
    }
}
/// Removes dependencies from every record in a value.
fn drop_from_value(value: &mut Value, names: &Names) {
    match value {
        Value::Record(record) => drop_from_record(Arc::make_mut(record), names, true),
        Value::List(items) if !items.is_empty() => {
            Arc::make_mut(items).iter_mut().for_each(|item| drop_from_value(item, names));
        }
        Value::Map(map) if !map.is_empty() => {
            Arc::make_mut(map).0.values_mut().for_each(|item| drop_from_value(item, names));
        }
        Value::Union(union) => {
            let Union { value, .. } = Arc::make_mut(union);
            drop_from_value(value, names);
        }
        Value::Opaque(opaque) => {
            if let Some(page) = opaque.downcast_ref::<crate::page::Page>() {
                let mut page = page.clone();
                page.results.iter_mut().for_each(|record| drop_from_record(record, names, true));
                *value = Value::opaque(page);
            }
        }
        _ => {}
    }
}
