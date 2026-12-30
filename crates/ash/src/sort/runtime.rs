//! In memory sorting (`Ash.Actions.Sort`).

use super::{Sort, SortItem, SortOrder};
use crate::expr::{EvalOpts, RefField};
use crate::filter::runtime::load_parents_of;
use crate::load::{LoadItem, LoadStatement};
use crate::query::QueryCalculation;
use crate::resource::calculation::IntoCalculation;
use crate::{Atom, Opts, Query, Record, Resource, Result, Value, atom, comparable};
use std::cmp::Ordering;
use std::collections::HashSet;
use std::sync::Arc;

/// Sorts records. What they are sorted by is loaded first when `opts` has a domain, but the
/// records are returned as they were given.
pub fn runtime_sort(records: Vec<Record>, sort: &Sort, opts: &EvalOpts) -> Result<Vec<Record>> {
    if records.len() < 2 || sort.is_empty() {
        return Ok(records);
    }
    let fields = sort_fields(sort);
    let loaded = load_fields(&records, &fields, opts)?;
    let order = sorted_order(loaded.as_deref().unwrap_or(&records), &fields);
    Ok(reorder(records, order))
}
/// [`runtime_sort`] that returns the records with the values that were loaded to sort them, for
/// keysets. Values of ad hoc calculations and aggregates are stored under their
/// [`runtime_sort_name`].
pub fn runtime_sort_keeping_values(
    records: Vec<Record>,
    sort: &Sort,
    opts: &EvalOpts,
) -> Result<Vec<Record>> {
    if records.is_empty() || sort.is_empty() {
        return Ok(records);
    }
    let fields = sort_fields(sort);
    let records = load_fields(&records, &fields, opts)?.unwrap_or(records);
    let order = sorted_order(&records, &fields);
    Ok(reorder(records, order))
}
/// Sorts records that were given their values by [`runtime_sort_keeping_values`] one by one.
pub(crate) fn sort_by_kept_values(records: Vec<Record>, sort: &Sort) -> Vec<Record> {
    let order = sorted_order(&records, &sort_fields(sort));
    reorder(records, order)
}
/// Keeps the first record for each distinct combination of the fields of `distinct`.
pub fn runtime_distinct(
    records: Vec<Record>,
    distinct: &Sort,
    opts: &EvalOpts,
) -> Result<Vec<Record>> {
    if records.len() < 2 || distinct.is_empty() {
        return Ok(records);
    }
    let fields = sort_fields(distinct);
    let loaded = load_fields(&records, &fields, opts)?;
    let mut seen = HashSet::new();
    let keep: Vec<bool> = loaded
        .as_deref()
        .unwrap_or(&records)
        .iter()
        .map(|record| seen.insert(sort_key(record, &fields)))
        .collect();
    let mut keep = keep.into_iter();
    Ok(records.into_iter().filter(|_| keep.next().unwrap_or(false)).collect())
}
/// The name of the value of an ad hoc calculation or aggregate at some index of a sort.
pub fn runtime_sort_name(index: usize) -> Value {
    Value::tuple([Value::Atom(atom!("__ash_runtime_sort__")), Value::from(index)])
}

/// Removes the values that [`runtime_sort_keeping_values`] left on the records. Nobody asked for
/// them, and field policies do not know about them.
pub fn forget_sort_values(records: &mut [Record]) {
    let is_requested = |name: &Value| !matches!(name.as_tuple(), Some([Value::Atom(tag), _]) if tag == "__ash_runtime_sort__");
    for record in records {
        record.calculations.0.retain(|name, _| is_requested(name));
        record.aggregates.0.retain(|name, _| is_requested(name));
    }
}

/// Gives ad hoc calculations and aggregates a name that does not conflict with anything else.
fn sort_fields(sort: &Sort) -> Vec<SortItem> {
    let rename = |(index, item): (usize, &SortItem)| {
        let field = match &item.field {
            RefField::Calculation(calculation) if calculation.load.is_none() => {
                let mut calculation = (**calculation).clone();
                calculation.name = runtime_sort_name(index);
                RefField::Calculation(Arc::new(calculation))
            }
            RefField::Aggregate(aggregate) if aggregate.load.is_none() => {
                let mut aggregate = (**aggregate).clone();
                aggregate.name = runtime_sort_name(index);
                RefField::Aggregate(Arc::new(aggregate))
            }
            field => field.clone(),
        };
        SortItem { field, order: item.order }
    };
    sort.iter().enumerate().map(rename).collect()
}

/// The records with all fields loaded, or `None` when nothing has to be loaded.
fn load_fields(
    records: &[Record],
    fields: &[SortItem],
    opts: &EvalOpts,
) -> Result<Option<Vec<Record>>> {
    let (Some(domain), Some(first)) = (opts.domain, records.first()) else { return Ok(None) };
    let resource = opts.resource.unwrap_or(first.resource);
    let mut load = LoadStatement::new();
    for item in fields {
        match &item.field {
            RefField::Calculation(calculation) => {
                load.push(LoadItem::from(resolve_parents(calculation, opts)?));
            }
            RefField::Aggregate(aggregate) => {
                load.push(LoadItem::from((**aggregate).clone()));
            }
            field if holds_attribute(records, field.name(), resource) => {}
            field => {
                load.push(field.name());
            }
        }
    }
    if load.is_empty() {
        return Ok(None);
    }
    let mut query = Query::new(resource).select(&[]).load(load);
    query.private.internal = true;
    let mut load_opts = Opts::new().domain(domain).authorize(false).reuse_values(true);
    load_opts.tenant = opts.tenant.clone();
    load_opts.as_of = opts.as_of.clone();
    if opts.maybe_not_distinct {
        let load =
            |record: &Record| crate::load_query(record.clone(), query.clone(), load_opts.clone());
        return records.iter().map(load).collect::<Result<_>>().map(Some);
    }
    crate::load_query(records.to_vec(), query, load_opts).map(Some)
}
/// Fills in the values that the expression of a calculation takes from parent records, because
/// loading it does not know them.
fn resolve_parents(calculation: &QueryCalculation, opts: &EvalOpts) -> Result<QueryCalculation> {
    let mut calculation = calculation.clone();
    if calculation.module.has_expression() && !opts.parent.is_empty() {
        let expr = crate::resource::calculation::expression(
            calculation.module.as_ref(),
            &calculation.context,
        );
        if crate::filter::has_parent_expr(&expr) {
            let parents = load_parents_of(&expr, opts)?;
            let (parent, outer) = (&parents[0], &parents[1..]);
            let expr = crate::data_layer::memory::resolve_parent_in(&expr, parent, outer, false)?;
            calculation.module = expr.into_calculation();
        }
    }
    Ok(calculation)
}
fn holds_attribute(records: &[Record], field: Atom, resource: Resource) -> bool {
    resource.attribute(field).is_some()
        && records.iter().all(|record| !record.get(field).is_some_and(Value::is_not_loaded))
}

/// The values that a record is sorted by. Fields without a value count as `nil`.
fn sort_key(record: &Record, fields: &[SortItem]) -> Vec<Value> {
    let value = |item: &SortItem| {
        let value = match &item.field {
            RefField::Calculation(calculation) => match calculation.load {
                Some(field) => record.get(field),
                None => record.calculations.get(&calculation.name),
            },
            RefField::Aggregate(aggregate) => match aggregate.load {
                Some(field) => record.get(field),
                None => record.aggregates.get(&aggregate.name),
            },
            field => record.get(field.name()),
        };
        match value {
            None | Some(Value::NotLoaded(_) | Value::ForbiddenField(_)) => Value::Nil,
            Some(value) => value.clone(),
        }
    };
    fields.iter().map(value).collect()
}
/// Compares two values in the direction of a sort.
pub fn compare_values(left: &Value, right: &Value, order: SortOrder) -> Ordering {
    let nil = if order.nils_first() { Ordering::Less } else { Ordering::Greater };
    match (left.is_nil(), right.is_nil()) {
        (true, true) => Ordering::Equal,
        (true, false) => nil,
        (false, true) => nil.reverse(),
        (false, false) if order.is_ascending() => comparable::compare(left, right),
        (false, false) => comparable::compare(right, left),
    }
}
fn sorted_order(records: &[Record], fields: &[SortItem]) -> Vec<usize> {
    let keys: Vec<Vec<Value>> = records.iter().map(|record| sort_key(record, fields)).collect();
    let compare = |left: usize, right: usize| {
        let pairs = keys[left].iter().zip(&keys[right]).zip(fields);
        pairs
            .map(|((left, right), item)| compare_values(left, right, item.order))
            .find(|ordering| ordering.is_ne())
            .unwrap_or(Ordering::Equal)
    };
    merge_sort((0..records.len()).collect(), &compare)
}
/// A stable sort. Values of different kinds do not always have a total order, which the sort
/// functions of the standard library may answer with a panic.
fn merge_sort(mut items: Vec<usize>, compare: &impl Fn(usize, usize) -> Ordering) -> Vec<usize> {
    if items.len() < 2 {
        return items;
    }
    let right = items.split_off(items.len() / 2);
    let mut left = merge_sort(items, compare).into_iter().peekable();
    let mut right = merge_sort(right, compare).into_iter().peekable();
    let mut merged = Vec::with_capacity(left.len() + right.len());
    while let (Some(a), Some(b)) = (left.peek(), right.peek()) {
        let next = if compare(*a, *b).is_gt() { right.next() } else { left.next() };
        merged.extend(next);
    }
    merged.extend(left);
    merged.extend(right);
    merged
}
fn reorder(records: Vec<Record>, order: Vec<usize>) -> Vec<Record> {
    let mut records: Vec<Option<Record>> = records.into_iter().map(Some).collect();
    order.into_iter().filter_map(|index| records[index].take()).collect()
}

/// Whether the sort of a query includes all fields of an identity or of the primary key, so that no
/// two records are equal in it.
pub fn sorting_on_identity(query: &Query) -> bool {
    let is_sorted_by = |key: &Atom| {
        let is_key = |item: &SortItem| match &item.field {
            RefField::Name(name) => name == key,
            RefField::Attribute(attribute) => attribute.name == *key,
            _ => false,
        };
        query.sort.iter().any(is_key)
    };
    let identities = query.resource.identities().iter().map(|identity| &identity.keys[..]);
    std::iter::once(query.resource.primary_key())
        .chain(identities)
        .any(|keys| keys.iter().all(is_sorted_by))
}
