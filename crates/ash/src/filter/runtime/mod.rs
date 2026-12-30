//! Filtering of records in memory (`Ash.Filter.Runtime`).

mod evaluator;
mod loading;
mod scenarios;

pub use loading::{load_for_expressions, runtime_calculation_name};
pub(crate) use loading::{load_for_parent, load_parents_of};
pub(crate) use scenarios::leads_nowhere;

use crate::expr::EvalOpts;
use crate::expr::eval::is_resolved;
use crate::expr::function::Evaluated;
use crate::{Atom, Domain, Expr, Record, Resource, Result, Value};
use chrono::{DateTime, Utc};
use evaluator::{Evaluator, Parents, Resolved, Scope};
use indexmap::IndexMap;
use loading::LoadContext;
use scenarios::RelationshipTree;
use std::borrow::Cow;

/// The records that match. Loads the related data that the expression needs, without authorization,
/// but returns the records as they were given. Records for which the result can not be determined
/// do not match.
pub fn filter_matches(
    records: Vec<Record>,
    expr: Option<&Expr>,
    opts: &EvalOpts,
) -> Result<Vec<Record>> {
    let (Some(expr), Some(first)) = (expr, records.first()) else { return Ok(records) };
    if expr.is_true() {
        return Ok(records);
    }
    let expr = resolve_names(expr, first.resource, opts)?;
    let keep = matching(&records.iter().collect::<Vec<_>>(), &expr, opts)?;
    let mut keep = keep.into_iter();
    Ok(records.into_iter().filter(|_| keep.next().unwrap_or(false)).collect())
}
/// Whether a single record matches, without loading anything.
pub fn matches(record: &Record, expr: &Expr, opts: &EvalOpts) -> Result<bool> {
    let expr = resolve_names(expr, record.resource, opts)?;
    let tree = RelationshipTree::of(&expr);
    record_matches(record, &expr, &tree, &Evaluator::new(opts), Parents::Records(&opts.parent))
}

fn resolve_names<'a>(expr: &'a Expr, resource: Resource, opts: &EvalOpts) -> Result<Cow<'a, Expr>> {
    if is_resolved(expr) {
        return Ok(Cow::Borrowed(expr));
    }
    let mut context = opts.hydrate_context();
    context.resource = Some(resource);
    context.root_resource = Some(resource);
    context.eval = false;
    crate::filter::hydrate_refs(expr, &context).map(Cow::Owned)
}
/// For each record, whether it matches an expression with resolved names.
fn matching(records: &[&Record], expr: &Expr, opts: &EvalOpts) -> Result<Vec<bool>> {
    let Some(first) = records.first() else { return Ok(vec![]) };
    let context = LoadContext::of(opts);
    let needed = loading::needed_data(expr);
    let loaded = loading::load_missing(records, first.resource, needed.at(0), context)?;
    let parents = loading::load_parents(&opts.parent, &needed, context)?;

    let tree = RelationshipTree::of(expr);
    let mut evaluator = Evaluator::new(opts);
    if records.len() > 1 {
        evaluator.index_lists(expr);
    }
    let parents = Parents::Records(parents.as_deref().unwrap_or(&opts.parent));
    let matches = |record| record_matches(record, expr, &tree, &evaluator, parents);
    match &loaded {
        Some(loaded) => loaded.iter().map(matches).collect(),
        None => records.iter().map(|record| matches(record)).collect(),
    }
}
/// Whether the expression is true for any combination of the related records that it refers to.
fn record_matches<'a>(
    record: &'a Record,
    expr: &'a Expr,
    tree: &'a RelationshipTree,
    evaluator: &Evaluator<'a>,
    parent: Parents<'a>,
) -> Result<bool> {
    if tree.is_empty() {
        let scope = Scope { record: Some(record), bindings: None, parent };
        return Ok(match evaluator.resolve(expr, &scope)? {
            Resolved::Known(value) => value.is_truthy(),
            Resolved::Unknown => false,
        });
    }
    tree.any_scenario(record, &mut |bindings| {
        let scope = Scope { record: Some(record), bindings: Some(bindings), parent };
        Ok(match evaluator.resolve(expr, &scope)? {
            Resolved::Known(value) if value.is_truthy() => Some(true),
            Resolved::Known(_) => None,
            Resolved::Unknown => Some(false),
        })
    })
}

/// Evaluates an expression with resolved names against a record.
pub(crate) fn evaluate(expr: &Expr, record: Option<&Record>, opts: &EvalOpts) -> Result<Evaluated> {
    evaluate_with(&Evaluator::new(opts), expr, record, opts)
}
/// [`evaluate`] for many records. With a domain in `opts`, missing data is loaded.
pub(crate) fn evaluate_records(
    expr: &Expr,
    records: &[Record],
    resource: Resource,
    opts: &EvalOpts,
) -> Result<Vec<Evaluated>> {
    let loaded = match opts.domain {
        Some(_) => {
            let records: Vec<&Record> = records.iter().collect();
            let needed = loading::needed_data(expr);
            loading::load_missing(&records, resource, needed.at(0), LoadContext::of(opts))?
        }
        None => None,
    };
    let mut evaluator = Evaluator::new(opts);
    evaluator.index_lists(expr);
    let records = loaded.as_deref().unwrap_or(records).iter();
    records.map(|record| evaluate_with(&evaluator, expr, Some(record), opts)).collect()
}
fn evaluate_with<'a>(
    evaluator: &Evaluator<'a>,
    expr: &'a Expr,
    record: Option<&'a Record>,
    opts: &'a EvalOpts,
) -> Result<Evaluated> {
    let scope = Scope { record, bindings: None, parent: Parents::Records(&opts.parent) };
    Ok(match evaluator.resolve(expr, &scope)? {
        Resolved::Known(value) => Evaluated::Known(value.into_owned()),
        Resolved::Unknown if opts.unknown_on_unknown_refs => Evaluated::Unknown,
        Resolved::Unknown => Evaluated::Known(Value::Nil),
    })
}
/// The record with everything that an expression refers to, or `None` when nothing is missing.
pub(crate) fn load_for_eval(
    record: &Record,
    expr: &Expr,
    resource: Resource,
    domain: Domain,
    opts: &EvalOpts,
) -> Result<Option<Record>> {
    let context = LoadContext { domain: Some(domain), ..LoadContext::of(opts) };
    let needed = loading::needed_data(expr);
    let loaded = loading::load_missing(&[record], resource, needed.at(0), context)?;
    Ok(loaded.and_then(|mut records| records.pop()))
}

/// Keeps the records of a temporal resource whose period contains `as_of`. Records without a period
/// are dropped. Records of other resources are all kept.
pub fn as_of_matches(
    mut records: Vec<Record>,
    resource: Resource,
    as_of: Option<DateTime<Utc>>,
) -> Vec<Record> {
    if let (Some(as_of), Some(attribute)) = (as_of, resource.temporal_attribute()) {
        let as_of = Value::from(as_of);
        records.retain(|record| {
            matches!(record.get(attribute), Some(Value::Range(period)) if period.contains(&as_of))
        });
    }
    records
}

/// The records at the end of a path of loaded relationships. Records on the way must match the
/// filter for the path up to them in `join_filters`, in which `parent(..)` refers to the record
/// before.
///
/// `None` when something is not loaded, and `unknown_on_unknown_refs` is set; without it, such
/// relationships are treated as empty.
pub fn get_related<'a>(
    records: impl IntoIterator<Item = &'a Record>,
    path: &[Atom],
    join_filters: &IndexMap<Vec<Atom>, Expr>,
    opts: &EvalOpts,
) -> Result<Option<Vec<&'a Record>>> {
    let mut found = vec![];
    for record in records {
        if join_filters.is_empty() {
            match scenarios::related_records(record, path, opts.unknown_on_unknown_refs) {
                Some(related) => found.extend(related),
                None => return Ok(None),
            }
        } else {
            let mut parents = opts.parent.clone();
            if !collect_joined(record, path, 0, join_filters, &mut parents, opts, &mut found)? {
                return Ok(None);
            }
        }
    }
    Ok(Some(found))
}
fn collect_joined<'a>(
    record: &'a Record,
    path: &[Atom],
    depth: usize,
    join_filters: &IndexMap<Vec<Atom>, Expr>,
    parents: &mut Vec<Record>,
    opts: &EvalOpts,
    found: &mut Vec<&'a Record>,
) -> Result<bool> {
    let step = path.get(depth..=depth).unwrap_or_default();
    if step.is_empty() {
        found.push(record);
        return Ok(true);
    }
    let Some(mut related) = scenarios::related_records(record, step, opts.unknown_on_unknown_refs)
    else {
        return Ok(false);
    };
    parents.insert(0, record.clone());
    if let (Some(filter), Some(first)) = (join_filters.get(&path[..=depth]), related.first()) {
        let opts = EvalOpts { parent: parents.clone(), ..opts.clone() };
        let filter = resolve_names(filter, first.resource, &opts)?;
        let mut keep = matching(&related, &filter, &opts)?.into_iter();
        related.retain(|_| keep.next().unwrap_or(false));
    }
    let mut known = true;
    for record in related {
        known = collect_joined(record, path, depth + 1, join_filters, parents, opts, found)?;
        if !known {
            break;
        }
    }
    parents.remove(0);
    Ok(known)
}
