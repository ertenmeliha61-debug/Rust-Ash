//! Moving dependencies to where the calculations that need them expect them.

use super::dependencies::usages;
use crate::actions::read::cleanup_field_auth;
use crate::actions::read::fields::Slot;
use crate::page::Page;
use crate::query::QueryCalculation;
use crate::resource::calculation::builtins::LoadRelationship;
use crate::types::{self, Rewrite, RewriteStep, RewriteTarget};
use crate::{Query, Record, Value};

/// The changes that have to be made to the records of a query before a calculation runs on them, so
/// that it finds its dependencies where it expects them.
pub fn all_rewrites(query: &Query, calculation: &QueryCalculation) -> Vec<Rewrite> {
    let mut rewrites = vec![];
    for (name, related) in &query.load {
        if let Some(related) = related {
            let step = RewriteStep::Relationship(*name);
            rewrites.extend(within(step, all_rewrites(related, calculation)));
        }
    }
    // What the queries of relationships that are loaded as dependencies load.
    for dependency in query.calculations.values() {
        if usages(&dependency.name).is_some()
            && let Some((relationship, related)) = loaded_relationship(dependency)
        {
            let step = RewriteStep::Relationship(relationship);
            rewrites.extend(within(step, all_rewrites(related, calculation)));
        }
    }
    let calculations = query.calculations.values().map(|c| (&c.name, Some(c)));
    let aggregates = query.aggregates.values().map(|a| (&a.name, None));
    for (name, dependency) in calculations.chain(aggregates) {
        for usage in usages(name).unwrap_or_default() {
            if !usage.is_for(calculation) {
                continue;
            }
            let related = dependency.and_then(loaded_relationship);
            rewrites.push(Rewrite::Move {
                path: vec![],
                target: usage.target.clone(),
                source: name.clone(),
            });
            if let (RewriteTarget::Relationship(relationship), Some((_, related)), Some(inner)) =
                (usage.target, related, dependency)
            {
                let step = RewriteStep::Relationship(relationship);
                rewrites.extend(within(step, all_rewrites(related, inner)));
            }
        }
    }
    for (name, load) in &query.load_through.calculation {
        let Some(through) = query.calculations.get(name) else { continue };
        let Some(type_) = &through.type_ else { continue };
        let step = RewriteStep::Calculation {
            name: through.name.clone(),
            load: through.load,
            type_: type_.clone(),
            constraints: through.constraints.clone(),
        };
        let nested = types::get_rewrites(type_, load, calculation, &through.constraints);
        rewrites.extend(within(step, nested));
    }
    for (name, load) in &query.load_through.attribute {
        let Some(attribute) = query.resource.attribute(*name) else { continue };
        let nested =
            types::get_rewrites(&attribute.type_, load, calculation, &attribute.constraints);
        rewrites.extend(within(RewriteStep::Attribute(*name), nested));
    }
    rewrites
}
/// The relationship that a calculation loads, with the query it uses.
fn loaded_relationship(calculation: &QueryCalculation) -> Option<(crate::Atom, &Query)> {
    let module = calculation.module.as_any()?.downcast_ref::<LoadRelationship>()?;
    Some((module.relationship, module.query.as_deref()?))
}
/// Prefixes the paths of rewrites with a step.
fn within(step: RewriteStep, rewrites: Vec<Rewrite>) -> impl Iterator<Item = Rewrite> {
    rewrites.into_iter().map(move |rewrite| match rewrite {
        Rewrite::Move { mut path, target, source } => {
            path.insert(0, step.clone());
            Rewrite::Move { path, target, source }
        }
        other => other,
    })
}

/// Applies rewrites to a value: a record, a list of records or a page.
pub fn rewrite(rewrites: &[Rewrite], value: Value) -> Value {
    if rewrites.is_empty() {
        return value;
    }
    match value {
        Value::Record(_) => {
            let record = value.into_record().into_iter().collect();
            rewrite_records(rewrites, record).pop().map_or(Value::Nil, Value::from)
        }
        Value::List(ref items) if items.iter().all(|item| matches!(item, Value::Record(_))) => {
            let records = value.wrap_list().into_iter().filter_map(Value::into_record).collect();
            Value::list(rewrite_records(rewrites, records))
        }
        Value::List(_) => {
            Value::list(value.wrap_list().into_iter().map(|item| rewrite(rewrites, item)))
        }
        Value::Opaque(ref opaque) => match opaque.downcast_ref::<Page>() {
            Some(page) => {
                let mut page = page.clone();
                page.results = rewrite_records(rewrites, page.results);
                Value::opaque(page)
            }
            None => value,
        },
        other => other,
    }
}

pub(super) fn rewrite_records(rewrites: &[Rewrite], mut records: Vec<Record>) -> Vec<Record> {
    let Some(resource) = records.first().map(|record| record.resource) else { return records };
    // The ones on the records themselves first, as others may be inside of what they move.
    let mut sorted: Vec<&Rewrite> = rewrites.iter().collect();
    sorted.sort_by_key(|rewrite| match rewrite {
        Rewrite::Move { path, .. } => path.len(),
        Rewrite::CleanupFieldAuth(_) => usize::MAX,
    });
    for change in sorted {
        match change {
            Rewrite::CleanupFieldAuth(load) => {
                records = cleanup_field_auth(records, resource, load);
            }
            Rewrite::Move { path, target, source } => match path.split_first() {
                None => records.iter_mut().for_each(|record| move_value(record, target, source)),
                Some((step, rest)) => {
                    let nested = [Rewrite::Move {
                        path: rest.to_vec(),
                        target: target.clone(),
                        source: source.clone(),
                    }];
                    records.iter_mut().for_each(|record| rewrite_step(record, step, &nested));
                }
            },
        }
    }
    records
}
fn move_value(record: &mut Record, target: &RewriteTarget, source: &Value) {
    match target {
        RewriteTarget::Relationship(name) => {
            let value = record.calculations.get(source).cloned().unwrap_or(Value::Nil);
            record.fields.insert(*name, value);
        }
        RewriteTarget::Calculation { name, load } => {
            let value = record.calculations.get(source).cloned().unwrap_or(Value::Nil);
            load.map_or(Slot::Calculation(name), Slot::Field).put(record, value);
        }
        RewriteTarget::Aggregate { name, load } => {
            // An aggregate that another one stands in for is a calculation that fetches it.
            let value = record.aggregates.get(source).or_else(|| record.calculations.get(source));
            let value = value.cloned().unwrap_or(Value::Nil);
            load.map_or(Slot::Aggregate(name), Slot::Field).put(record, value);
        }
    }
}
fn rewrite_step(record: &mut Record, step: &RewriteStep, nested: &[Rewrite]) {
    match step {
        RewriteStep::Relationship(name) => {
            if let Some(value) = record.fields.get_mut(name) {
                *value = rewrite(nested, std::mem::take(value));
            }
        }
        RewriteStep::Attribute(name) => {
            if let Some(attribute) = record.resource.attribute(*name)
                && let Some(value) = record.fields.get_mut(name)
            {
                let taken = std::mem::take(value);
                *value = types::rewrite(&attribute.type_, taken, nested, &attribute.constraints);
            }
        }
        RewriteStep::Calculation { name, load, type_, constraints } => {
            let slot = load.map_or(Slot::Calculation(name), Slot::Field);
            if let Some(value) = slot.get_mut(record) {
                *value = types::rewrite(type_, std::mem::take(value), nested, constraints);
            }
        }
        // Unions handle their members themselves.
        RewriteStep::Member(_) => {}
    }
}
