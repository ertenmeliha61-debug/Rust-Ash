//! In memory evaluation.

use super::Expr;
use super::function::Evaluated;
use super::template::{TemplateOpts, fill_template};
use crate::filter::{HydrateContext, hydrate_refs, runtime};
use crate::{AsOf, Domain, Map, Record, Resource, Result, Value};
use std::borrow::Cow;

/// What an expression is evaluated against.
#[derive(Clone, Debug, Default)]
pub struct EvalOpts {
    pub record: Option<Record>,
    /// The parents for `parent(..)`, innermost first.
    pub parent: Vec<Record>,
    /// The resource that names are resolved against. Defaults to the one of the record.
    pub resource: Option<Resource>,
    /// With a domain, related data that the expression needs is loaded.
    pub domain: Option<Domain>,
    pub actor: Option<Value>,
    pub tenant: Option<Value>,
    /// Temporal data that the expression needs is loaded as of this instant. Records that remember
    /// when they were read, and nothing else, do not need it.
    pub as_of: Option<AsOf>,
    pub args: Map,
    pub context: Map,
    /// Return unknown for refs that are not loaded, instead of `nil`.
    pub unknown_on_unknown_refs: bool,
    /// The values that `upsert_conflict(..)` refers to.
    pub conflicting_upsert_values: Option<Record>,
    /// Several records may have the same primary key, but different calculations, so what they are
    /// sorted by has to be loaded for one record at a time.
    pub maybe_not_distinct: bool,
}
impl EvalOpts {
    pub(crate) fn hydrate_context(&self) -> HydrateContext {
        let resource = self.resource.or(self.record.as_ref().map(|record| record.resource));
        HydrateContext {
            resource,
            root_resource: resource,
            parent_stack: self.parent.iter().map(|parent| parent.resource).collect(),
            eval: true,
            conflicting_upsert_values: self.conflicting_upsert_values.clone(),
            ..Default::default()
        }
    }
}

/// Fills templates, resolves names, and evaluates (`Ash.Expr.eval/2`).
///
/// Templates without a matching option are unknown. An unknown result becomes `nil`, unless
/// `unknown_on_unknown_refs` is set.
pub fn eval(expr: &Expr, opts: &EvalOpts) -> Result<Evaluated> {
    let given = |map| Some(map).filter(|map: &&Map| !map.is_empty());
    let expr = fill_template(
        expr,
        &TemplateOpts {
            actor: opts.actor.as_ref(),
            tenant: opts.tenant.as_ref(),
            args: given(&opts.args),
            context: given(&opts.context),
            ..Default::default()
        },
    )?;
    eval_hydrated(&hydrate_refs(&expr, &opts.hydrate_context())?, opts)
}
/// Evaluates an expression whose names are resolved.
pub fn eval_hydrated(expr: &Expr, opts: &EvalOpts) -> Result<Evaluated> {
    let expr = if is_resolved(expr) {
        Cow::Borrowed(expr)
    } else {
        Cow::Owned(hydrate_refs(expr, &opts.hydrate_context())?)
    };
    let loaded;
    let record = match (&opts.record, opts.domain, opts.resource) {
        (Some(record), Some(domain), resource) => {
            let resource = resource.unwrap_or(record.resource);
            loaded = runtime::load_for_eval(record, &expr, resource, domain, opts)?;
            loaded.as_ref().or(Some(record))
        }
        (record, ..) => record.as_ref(),
    };
    runtime::evaluate(&expr, record, opts)
}

/// Evaluates an expression against each of many records of one resource. This is faster than
/// evaluating it record by record, and does not need to copy the records. The `record` in `opts` is
/// ignored.
pub fn eval_records(expr: &Expr, records: &[Record], opts: &EvalOpts) -> Result<Vec<Evaluated>> {
    let Some(first) = records.first() else { return Ok(vec![]) };
    let resource = opts.resource.unwrap_or(first.resource);
    let expr = if is_resolved(expr) {
        Cow::Borrowed(expr)
    } else {
        let context = HydrateContext {
            resource: Some(resource),
            root_resource: Some(resource),
            ..opts.hydrate_context()
        };
        Cow::Owned(hydrate_refs(expr, &context)?)
    };
    runtime::evaluate_records(&expr, records, resource, opts)
}

/// Whether every name in an expression was resolved.
pub(crate) fn is_resolved(expr: &Expr) -> bool {
    !expr.any(&mut |node| match node {
        Expr::Call(_) => true,
        Expr::Ref(reference) => matches!(reference.field, super::RefField::Name(_)),
        _ => false,
    })
}
