//! Building blocks for data layers that keep rows in memory and evaluate queries themselves: storing
//! and loading rows, filters, aggregates, calculations and the decisions of an upsert.

use super::{BulkCreateOptions, DlResult, Upserted};
use crate::changeset::{BulkPosition, ChangesetData};
use crate::error::{ErrorKind, TypeError};
use crate::expr::function::Evaluated;
use crate::expr::{BoolOp, EvalOpts, Operator, RefField};
use crate::filter::{
    Filter, HydrateContext, fetch_simple_equality_predicate, hydrate_refs, runtime,
};
use crate::gettext::error_message;
use crate::load::{LoadItem, LoadStatement};
use crate::process::with_stack;
use crate::query::{Aggregate, AggregateOpts, QueryCalculation};
use crate::resource::{ActionType, AggregateKind, Attribute, Identity};
use crate::sort::runtime::runtime_sort;
use crate::types::StorageType;
use crate::{
    AsOf, AshError, Atom, Changeset, Domain, Expr, Map, Opts, Query, Record, Resource, Result,
    Value, comparable, types,
};
use bigdecimal::BigDecimal;
use indexmap::IndexMap;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::sync::Arc;

/// The stored form of a record: the native value of each attribute.
pub type Row = IndexMap<Atom, Value>;

// ---------------------------------------------------------------------------------- Rows

/// Converts the values of attributes to their native form. Other names are ignored.
pub fn dump_row(values: &IndexMap<Atom, Value>, resource: Resource) -> Result<Row> {
    let mut row = Row::with_capacity(values.len());
    for attribute in resource.attributes() {
        let Some(value) = values.get(&attribute.name) else { continue };
        let dumped = types::dump_to_native(&attribute.type_, value.clone(), &attribute.constraints)
            .map_err(|error| match error {
                TypeError::Invalid => AshError::unknown(format!(
                    "Failed to dump {value:?} as type {:?}",
                    attribute.type_
                )),
                error => error.into(),
            })?;
        row.insert(attribute.name, dumped);
    }
    Ok(row)
}
/// Builds the record that is stored in a row.
pub fn cast_row(row: &Row, resource: Resource) -> Result<Record> {
    let mut record = Record::new(resource);
    for attribute in resource.attributes() {
        record.fields.insert(attribute.name, cast_field(row, attribute, resource)?);
    }
    record.state = crate::value::RecordState::Loaded;
    Ok(record)
}
/// The value of an attribute that is stored in a row.
pub fn cast_field(row: &Row, attribute: &Attribute, resource: Resource) -> Result<Value> {
    match row.get(&attribute.name) {
        None | Some(Value::Nil) => Ok(Value::Nil),
        Some(value) => types::cast_stored(&attribute.type_, value.clone(), &attribute.constraints)
            .map_err(|_| {
                AshError::new(ErrorKind::InvalidStoredData).resource(resource).field(attribute.name)
            }),
    }
}
pub fn cast_rows<R: AsRef<Row>>(
    rows: impl IntoIterator<Item = R>,
    resource: Resource,
) -> Result<Vec<Record>> {
    rows.into_iter().map(|row| cast_row(row.as_ref(), resource)).collect()
}

// ---------------------------------------------------------------------------------- Filters

/// Who a query runs for. Filters and calculations may have to read related data.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reader {
    pub domain: Option<Domain>,
    pub actor: Option<Value>,
    pub tenant: Option<Value>,
    /// Related records are read as of this instant.
    pub as_of: Option<AsOf>,
}
impl Reader {
    /// The reader of a query, from the context made by [`super::query_context`].
    pub fn from_context(domain: Option<Domain>, context: &Map) -> Self {
        let private = context.get_atom("private");
        let get = |name| private.and_then(|p| p.get_field(name)).cloned();
        let as_of = get("as_of").map(AsOf::from);
        Reader { domain, actor: get("actor"), tenant: get("tenant"), as_of }
    }
    pub fn from_changeset(changeset: &Changeset) -> Self {
        Reader {
            domain: changeset.domain,
            actor: changeset.private.actor.clone(),
            tenant: changeset.tenant.clone(),
            as_of: changeset.as_of.as_ref().and_then(AsOf::write_instant).map(AsOf::from),
        }
    }
    pub fn eval_opts(&self, resource: Resource) -> EvalOpts {
        EvalOpts {
            resource: Some(resource),
            domain: self.domain,
            actor: self.actor.clone(),
            tenant: self.tenant.clone(),
            as_of: self.as_of.clone(),
            ..Default::default()
        }
    }
    /// The records that match a filter.
    pub fn filter(&self, records: Vec<Record>, filter: Option<&Filter>) -> Result<Vec<Record>> {
        self.filter_with_parents(records, filter, &[])
    }
    /// [`Reader::filter`] for filters that may refer to the records in `parents` with `parent(..)`,
    /// innermost first.
    pub fn filter_with_parents(
        &self,
        records: Vec<Record>,
        filter: Option<&Filter>,
        parents: &[Record],
    ) -> Result<Vec<Record>> {
        let Some(filter) = filter.filter(|filter| !is_unrestricted(filter)) else {
            return Ok(records);
        };
        if records.is_empty() {
            return Ok(records);
        }
        let opts = EvalOpts { parent: parents.to_vec(), ..self.eval_opts(filter.resource) };
        runtime::filter_matches(records, filter.expression.as_ref(), &opts)
    }
    pub fn matches(&self, record: &Record, filter: Option<&Filter>) -> Result<bool> {
        match filter.filter(|filter| !is_unrestricted(filter)) {
            Some(filter) => Ok(!self.filter(vec![record.clone()], Some(filter))?.is_empty()),
            None => Ok(true),
        }
    }
}
/// Whether a filter matches every record.
pub fn is_unrestricted(filter: &Filter) -> bool {
    filter.expression.as_ref().is_none_or(Expr::is_true)
}
/// Whether the evaluation of an expression can fail with an error of its own, so that it matters
/// which records it is evaluated for.
pub fn raises(expr: &Expr) -> bool {
    expr.any(&mut |expr| match expr {
        Expr::Function(function) => matches!(function.func.name().as_str(), "error" | "required!"),
        _ => false,
    })
}
/// The primary keys of the only records that a filter can match, for reading them without a scan.
/// `None` when the filter may match more, or when equal keys may not be the same value.
pub fn exact_primary_keys(resource: Resource, filter: &Filter) -> Option<ExactKeys> {
    let expr = filter.expression.as_ref()?;
    let mut fields = vec![];
    for name in resource.primary_key() {
        let attribute = resource.attribute(*name)?;
        fields.push((*name, types::storage_type(&attribute.type_, &attribute.constraints)));
    }
    if fields.is_empty() {
        return None;
    }
    let mut keys = exact_keys(expr, &fields)?;
    let mut known = HashSet::new();
    keys.retain(|key| known.insert(key.clone()));
    Some(keys)
}
type ExactKeys = Vec<Vec<(Atom, Value)>>;
fn exact_keys(expr: &Expr, fields: &[(Atom, StorageType)]) -> Option<ExactKeys> {
    with_stack(|| exact_keys_of(expr, fields))
}
fn exact_keys_of(expr: &Expr, fields: &[(Atom, StorageType)]) -> Option<ExactKeys> {
    let exact = |(name, storage): &(Atom, StorageType), value: Value| {
        let is_exact = matches!(
            (storage, &value),
            (StorageType::Uuid | StorageType::String, Value::Str(_))
                | (StorageType::Integer, Value::Int(_))
        );
        is_exact.then_some((*name, value))
    };
    let equal =
        |field: &(Atom, StorageType)| exact(field, fetch_simple_equality_predicate(expr, field.0)?);
    if !raises(expr)
        && let Some(key) = fields.iter().map(equal).collect()
    {
        return Some(vec![key]);
    }
    match expr {
        // The left side is evaluated for all records.
        Expr::Bool(BoolOp::And, left, right) => exact_keys(left, fields)
            .or_else(|| if raises(left) { None } else { exact_keys(right, fields) }),
        Expr::Bool(BoolOp::Or, left, right) => {
            let mut keys = exact_keys(left, fields)?;
            keys.extend(exact_keys(right, fields)?);
            Some(keys)
        }
        Expr::Op(op) if op.op == Operator::In => {
            let ([field], Expr::Ref(reference)) = (fields, &op.left) else { return None };
            if !reference.relationship_path.is_empty() || reference.name() != field.0 {
                return None;
            }
            let values = op.right.to_value()?.into_list()?;
            values.into_iter().map(|value| Some(vec![exact(field, value)?])).collect()
        }
        _ => None,
    }
}
/// The error for a write to a record that is gone, or does not match the filter of the changeset.
pub fn stale_record(resource: Resource, filter: Option<&Filter>) -> AshError {
    let error = AshError::new(ErrorKind::StaleRecord).resource(resource);
    match filter.and_then(|filter| filter.expression.as_ref()) {
        Some(expression) => {
            error.with("filter", Value::expr(crate::filter::redact_filter(expression)))
        }
        None => error,
    }
}

/// Evaluates the expressions of a changeset for a record.
pub fn evaluate_atomics(
    atomics: &[(Atom, Expr)],
    record: &Record,
    changeset: &Changeset,
) -> Result<IndexMap<Atom, Value>> {
    let opts = EvalOpts {
        record: Some(record.clone()),
        unknown_on_unknown_refs: true,
        ..Reader::from_changeset(changeset).eval_opts(record.resource)
    };
    atomics.iter().map(|(name, expr)| Ok((*name, evaluate(expr, &opts)?))).collect()
}
fn evaluate(expr: &Expr, opts: &EvalOpts) -> Result<Value> {
    match crate::expr::eval(expr, opts)? {
        Evaluated::Known(value) => Ok(value),
        Evaluated::Unknown => {
            Err(AshError::unknown(format!("Could not evaluate expression {expr:?}")))
        }
    }
}
/// Evaluates expressions that do not depend on any row.
pub fn calculate(resource: Resource, exprs: &[Expr], context: &Map) -> Result<Vec<Value>> {
    let private = context.get_atom("private");
    let get = |name| private.and_then(|p| p.get_field(name)).cloned();
    let opts = EvalOpts {
        resource: Some(resource),
        actor: get("actor"),
        tenant: get("tenant"),
        context: context.clone(),
        ..Default::default()
    };
    exprs.iter().map(|expr| crate::eval(expr, &opts)).collect()
}

// ---------------------------------------------------------------------------------- Calculations

/// Adds the values of calculations to records.
///
/// Everything that the calculations refer to is loaded up front, for all records at once. The
/// loaded records are only used to evaluate the expressions: the values are put on the records as
/// they were given.
pub fn add_calculations(
    mut records: Vec<Record>,
    calculations: &[(QueryCalculation, Expr)],
    resource: Resource,
    domain: Option<Domain>,
    parents: &[Record],
) -> Result<Vec<Record>> {
    if records.is_empty() || calculations.is_empty() {
        return Ok(records);
    }
    type Group<'a> = (Reader, Vec<&'a QueryCalculation>, Vec<Expr>);
    let mut groups: Vec<Group<'_>> = vec![];
    for (calculation, expr) in calculations {
        let expr = hydrate_refs(expr, &HydrateContext::new(resource))?;
        let base = &calculation.context.base;
        let reader = Reader {
            domain,
            actor: base.actor.clone(),
            tenant: base.tenant.clone(),
            as_of: base.as_of.clone(),
        };
        let group = groups.iter_mut().find(|(other, ..)| *other == reader);
        match group {
            Some((_, calculations, exprs)) => {
                calculations.push(calculation);
                exprs.push(expr);
            }
            None => groups.push((reader, vec![calculation], vec![expr])),
        }
    }
    for (reader, calculations, exprs) in groups {
        let mut opts = EvalOpts { parent: parents.to_vec(), ..reader.eval_opts(resource) };
        let loaded = runtime::load_for_expressions(
            records.clone(),
            &exprs.iter().collect::<Vec<_>>(),
            resource,
            &opts,
        )?;
        // Everything is loaded now.
        opts.domain = None;
        for (calculation, expr) in calculations.iter().zip(&exprs) {
            let values = crate::expr::eval_records(expr, &loaded, &opts)?;
            for (record, value) in records.iter_mut().zip(values) {
                let value = match value {
                    Evaluated::Known(value) => value,
                    Evaluated::Unknown => Value::Nil,
                };
                match calculation.load {
                    Some(field) => record.fields.insert(field, value),
                    None => record.calculations.insert(calculation.name.clone(), value),
                };
            }
        }
    }
    Ok(records)
}

// ---------------------------------------------------------------------------------- Aggregates

/// Adds the values of aggregates to records. Related records are read without authorization: the
/// filters of the aggregates already contain what the actor may see.
pub fn add_aggregates(
    mut records: Vec<Record>,
    aggregates: &[Aggregate],
    domain: Option<Domain>,
) -> Result<Vec<Record>> {
    if records.is_empty() {
        return Ok(records);
    }
    for aggregate in aggregates {
        let values = if aggregate.related {
            aggregate_related(&records, aggregate, domain)?
        } else {
            aggregate_unrelated(&records, aggregate, domain)?
        };
        for (record, value) in records.iter_mut().zip(values) {
            match aggregate.load {
                Some(field) => record.fields.insert(field, value),
                None => record.aggregates.insert(aggregate.name.clone(), value),
            };
        }
    }
    Ok(records)
}

/// The context of an aggregate has the tenant of the read. An aggregate that was given a tenant has
/// it on its query, and is read in that tenant.
fn aggregate_reader(aggregate: &Aggregate, domain: Option<Domain>) -> Reader {
    let get = |name| aggregate.context.get_atom(name).cloned();
    let own_tenant = aggregate.query.as_ref().and_then(|query| query.tenant.clone());
    Reader {
        domain,
        actor: get("actor"),
        tenant: own_tenant.or_else(|| get("tenant")),
        as_of: aggregate.query.as_ref().and_then(|query| query.as_of.clone()),
    }
}
fn is_authorized(aggregate: &Aggregate) -> bool {
    aggregate.context.get_atom("authorize?").is_some_and(Value::is_truthy)
}
fn read_opts(reader: &Reader) -> Opts {
    let mut opts = Opts::new();
    opts.domain = reader.domain;
    opts.actor = reader.actor.clone();
    opts.tenant = reader.tenant.clone();
    opts.as_of = reader.as_of.clone();
    opts
}

fn aggregate_related(
    records: &[Record],
    aggregate: &Aggregate,
    domain: Option<Domain>,
) -> Result<Vec<Value>> {
    let source = records[0].resource;
    let path = &aggregate.relationship_path;
    let destination = source.related(path).ok_or_else(|| {
        AshError::framework(format!("{source:?} has no relationship path {path:?}"))
    })?;
    let reader = aggregate_reader(aggregate, domain);
    let query = match &aggregate.query {
        Some(query) => (**query).clone(),
        None => Query::new(destination),
    };
    let field = aggregated_field(aggregate, destination);

    let mut related_query = query.clone();
    related_query.load.clear();
    related_query.private.authorize = Some(false);
    // The filter can only be applied for each record when it refers to it.
    let has_parent = filter_has_parent(&query);
    if has_parent {
        related_query.filter = None;
    }
    let mut load = Query::new(source).load(load_at_path(path, |last| (last, related_query).into()));
    // A field that has to be loaded as the actor is loaded once the related records were read.
    let field_as_actor = loads_as_actor(field.as_ref(), destination, aggregate);
    if !field_as_actor {
        let nested = field.iter().map(field_to_load).collect::<Vec<_>>();
        load = load.load(LoadStatement::at_path(path, nested.into()));
    }
    load.private.internal = true;
    // What `modify_query` does, such as setting a limit, is about the records related to one record.
    let at_once = if modifies_query(source, path, &query) { 1 } else { records.len() };
    let mut loaded = Vec::with_capacity(records.len());
    for records in records.chunks(at_once) {
        let opts = read_opts(&reader).authorize(false);
        loaded.extend(crate::load_query(records.to_vec(), load.clone(), opts)?);
    }

    let sort_opts = EvalOpts { actor: None, ..reader.eval_opts(destination) };
    records
        .iter()
        .zip(&loaded)
        .map(|(record, loaded)| {
            let opts = EvalOpts { domain, ..Default::default() };
            let related = runtime::get_related([loaded], path, &aggregate.join_filters, &opts)?;
            let related = related.unwrap_or_default().into_iter().cloned().collect();
            // Loads what the filter takes from the parent, such as `parent(author.name)`. What was
            // loaded to be aggregated can be something else.
            let parent = std::slice::from_ref(record);
            let related = reader.filter_with_parents(related, query.filter.as_ref(), parent)?;
            let mut related = runtime_sort(related, &query.sort, &sort_opts)?;
            if field_as_actor && let Some(field) = &field {
                related = load_field(related, field, &reader, true)?;
            }
            aggregate_value(&related, aggregate, field.as_ref())
        })
        .collect()
}
/// Whether an action that reads the records at the end of a path has a `modify_query`.
fn modifies_query(source: Resource, path: &[Atom], query: &Query) -> bool {
    let mut resource = source;
    let mut steps = path.iter().map_while(|name| {
        let relationship = resource.relationship(*name)?;
        resource = relationship.destination();
        match relationship.read_action {
            Some(name) => resource.action(name),
            None => resource.primary_action(ActionType::Read),
        }
    });
    steps.any(|action| action.modify_query.is_some())
        || query.action.as_ref().is_some_and(|action| action.modify_query.is_some())
}
fn load_at_path(path: &[Atom], leaf: impl FnOnce(Atom) -> LoadItem) -> LoadStatement {
    let (last, init) = path.split_last().expect("a related aggregate has a relationship path");
    LoadStatement::at_path(init, LoadStatement(vec![leaf(*last)]))
}

fn aggregate_unrelated(
    records: &[Record],
    aggregate: &Aggregate,
    domain: Option<Domain>,
) -> Result<Vec<Value>> {
    let query = aggregate
        .query
        .as_deref()
        .ok_or_else(|| AshError::framework("an unrelated aggregate needs a query"))?;
    let reader = aggregate_reader(aggregate, domain);
    let opts = read_opts(&reader).authorize(is_authorized(aggregate));
    let run = |query: Query| -> Result<Value> {
        if let AggregateKind::Custom(_) = aggregate.kind {
            let field = aggregated_field(aggregate, query.resource);
            let mut related = crate::read(query, opts.clone())?.into_records();
            if let Some(field) = &field {
                related = load_field(related, field, &reader, false)?;
            }
            return aggregate_value(&related, aggregate, field.as_ref());
        }
        let name = Atom::new("value");
        let options = AggregateOpts {
            field: aggregate.field.clone(),
            uniq: aggregate.uniq,
            include_nil: aggregate.include_nil,
            ..Default::default()
        };
        let mut values =
            crate::aggregate(query, vec![(name, aggregate.kind.clone(), options)], opts.clone())?;
        Ok(match values.remove_name(name) {
            None | Some(Value::Nil) => aggregate.default_value.clone(),
            Some(value) => value,
        })
    };
    if filter_has_parent(query) {
        let resolved = |record| resolve_parent(query.clone(), record, false);
        records.iter().map(|record| run(resolved(record)?)).collect()
    } else {
        Ok(vec![run(query.clone())?; records.len()])
    }
}
fn filter_has_parent(query: &Query) -> bool {
    let expression = query.filter.as_ref().and_then(|filter| filter.expression.as_ref());
    expression.is_some_and(|expr| expr.any(&mut |e| matches!(e, Expr::Parent(_))))
}

/// Replaces the `parent(..)` expressions in the filter of a query that refer to `parent` with their
/// values. With `strict`, values that can not be determined are an error instead of `nil`.
pub fn resolve_parent(mut query: Query, parent: &Record, strict: bool) -> Result<Query> {
    if let Some(expression) = query.filter.as_mut().and_then(|filter| filter.expression.as_mut()) {
        *expression = resolve_parent_in(expression, parent, &[], strict)?;
    }
    Ok(query)
}
/// [`resolve_parent`] for an expression. `outer` are the parents of the parent, innermost first.
pub fn resolve_parent_in(
    expr: &Expr,
    parent: &Record,
    outer: &[Record],
    strict: bool,
) -> Result<Expr> {
    let opts = EvalOpts {
        record: Some(parent.clone()),
        resource: Some(parent.resource),
        parent: outer.to_vec(),
        unknown_on_unknown_refs: strict,
        ..Default::default()
    };
    replace_parent(expr, 0, &opts)
}
/// `depth` is the number of scopes between `expr` and the outermost one.
fn replace_parent(expr: &Expr, depth: usize, opts: &EvalOpts) -> Result<Expr> {
    match expr {
        Expr::Parent(inner) if depth == 0 => match crate::expr::eval(inner, opts)? {
            Evaluated::Known(value) => Ok(Expr::Value(value)),
            Evaluated::Unknown if opts.unknown_on_unknown_refs => Err(AshError::unknown(
                "could not resolve a `parent/1` expression in a through relationship step",
            )),
            Evaluated::Unknown => Ok(Expr::Value(Value::Nil)),
        },
        Expr::Parent(inner) => Ok(Expr::Parent(Arc::new(replace_parent(inner, depth - 1, opts)?))),
        Expr::Exists(_) => {
            expr.try_map_children(&mut |child| replace_parent(child, depth + 1, opts))
        }
        _ => expr.try_map_children(&mut |child| replace_parent(child, depth, opts)),
    }
}

/// The field that is aggregated: by default the first primary key field.
fn aggregated_field(aggregate: &Aggregate, resource: Resource) -> Option<RefField> {
    let default = || resource.primary_key().first().map(|key| RefField::Name(*key));
    aggregate.field.clone().or_else(default)
}
fn is_attribute(field: &RefField, resource: Resource) -> bool {
    match field {
        RefField::Name(name) => resource.attribute(*name).is_some(),
        RefField::Attribute(_) => true,
        _ => false,
    }
}
fn field_to_load(field: &RefField) -> LoadItem {
    match field {
        RefField::Calculation(calculation) => (**calculation).clone().into(),
        RefField::Aggregate(aggregate) => (**aggregate).clone().into(),
        field => LoadItem::field(field.name()),
    }
}
/// An aggregate or an expression calculation that is aggregated is authorized before it gets here,
/// so it is loaded as it is. A calculation without an expression loads what it needs itself, so it
/// is loaded as the actor when the aggregate is authorized.
fn loads_as_actor(field: Option<&RefField>, resource: Resource, aggregate: &Aggregate) -> bool {
    aggregate.authorize
        && is_authorized(aggregate)
        && match field {
            Some(RefField::Calculation(calculation)) => !calculation.module.has_expression(),
            Some(RefField::Name(name)) => {
                resource.calculation(*name).is_some_and(|c| !c.calculation.has_expression())
            }
            _ => false,
        }
}
/// Loads the field of an aggregate on records that come straight from a table. They have no `as_of`
/// of their own, so the reader has to have the one that they were read at.
fn load_field(
    records: Vec<Record>,
    field: &RefField,
    reader: &Reader,
    as_actor: bool,
) -> Result<Vec<Record>> {
    let Some(resource) = records.first().map(|record| record.resource) else {
        return Ok(records);
    };
    if is_attribute(field, resource) {
        return Ok(records);
    }
    // An internal read may skip authorization even when the domain always authorizes.
    let mut query = Query::new(resource).load(field_to_load(field));
    query.private.internal = true;
    crate::load_query(records, query, read_opts(reader).authorize(as_actor))
}

/// Computes aggregates over records of `resource`, each over the records that match the filter of
/// its query.
pub fn aggregate_records(
    records: &[Record],
    aggregates: &[Aggregate],
    resource: Resource,
    domain: Option<Domain>,
    as_of: Option<AsOf>,
) -> Result<Map> {
    let mut values = Map::new();
    for aggregate in aggregates {
        let mut reader = aggregate_reader(aggregate, domain);
        reader.as_of = as_of.clone().or(reader.as_of);
        let filter = aggregate.query.as_ref().and_then(|query| query.filter.as_ref());
        let field = aggregated_field(aggregate, resource);
        let mut matches = Cow::Borrowed(records);
        if filter.is_some_and(|filter| !is_unrestricted(filter)) {
            matches = reader.filter(records.to_vec(), filter)?.into();
        }
        if let Some(field) = &field
            && !is_attribute(field, resource)
        {
            let as_actor = loads_as_actor(Some(field), resource, aggregate);
            matches = load_field(matches.into_owned(), field, &reader, as_actor)?.into();
        }
        let value = aggregate_value(&matches, aggregate, field.as_ref())?;
        values.insert(aggregate.name.clone(), value);
    }
    Ok(values)
}

fn field_value(record: &Record, field: Option<&RefField>) -> Value {
    let anonymous = |values: &Map, name: &Value| values.get(name).cloned().unwrap_or(Value::Nil);
    match field {
        None => Value::Nil,
        Some(RefField::Name(name)) => record.value(*name),
        Some(RefField::Attribute(attribute)) => record.value(attribute.name),
        Some(RefField::Calculation(calculation)) => match calculation.load {
            Some(field) => record.value(field),
            None => anonymous(&record.calculations, &calculation.name),
        },
        Some(RefField::Aggregate(aggregate)) => match aggregate.load {
            Some(field) => record.value(field),
            None => anonymous(&record.aggregates, &aggregate.name),
        },
    }
}
/// The value of an aggregate over the values of a field in sorted records.
pub fn aggregate_value(
    records: &[Record],
    aggregate: &Aggregate,
    field: Option<&RefField>,
) -> Result<Value> {
    if aggregate.kind == AggregateKind::Exists {
        return Ok(Value::Bool(!records.is_empty()));
    }
    // Without a primary key there may be no field to count.
    if aggregate.kind == AggregateKind::Count && field.is_none() {
        return Ok(Value::from(records.len()));
    }
    let mut values: Vec<Value> = records.iter().map(|record| field_value(record, field)).collect();
    let keeps_nil = aggregate.include_nil
        && matches!(
            aggregate.kind,
            AggregateKind::First | AggregateKind::List | AggregateKind::Custom(_)
        );
    if !keeps_nil {
        values.retain(|value| !value.is_nil());
    }
    if aggregate.uniq && aggregate.kind != AggregateKind::First {
        let mut seen = HashSet::with_capacity(values.len());
        values.retain(|value| seen.insert(value.clone()));
    }
    let extreme = |values: Vec<Value>, wanted: std::cmp::Ordering| {
        values.into_iter().reduce(|best, value| {
            if comparable::compare(&value, &best) == wanted { value } else { best }
        })
    };
    let value = match &aggregate.kind {
        AggregateKind::Count => Some(Value::from(values.len())),
        AggregateKind::Exists => unreachable!("handled above"),
        AggregateKind::First => values.into_iter().next(),
        AggregateKind::List => Some(Value::List(Arc::new(values))),
        AggregateKind::Sum => sum(values)?,
        AggregateKind::Avg => {
            let count = values.len();
            sum(values)?.map(|total| match total {
                Value::Decimal(total) => {
                    Value::decimal(divide(&total, &BigDecimal::from(count as u64)))
                }
                total => Value::Float(total.as_f64().unwrap_or(f64::NAN) / count as f64),
            })
        }
        AggregateKind::Max => extreme(values, std::cmp::Ordering::Greater),
        AggregateKind::Min => extreme(values, std::cmp::Ordering::Less),
        AggregateKind::Custom(_) => {
            let implementation = aggregate.implementation.as_ref().ok_or_else(|| {
                AshError::framework(format!("{aggregate:?} has no implementation"))
            })?;
            Some(implementation.aggregate(&values)?)
        }
    };
    Ok(match value {
        None | Some(Value::Nil) => aggregate.default_value.clone(),
        Some(value) => value,
    })
}
fn sum(values: Vec<Value>) -> Result<Option<Value>> {
    let mut values = values.into_iter();
    let Some(first) = values.next() else {
        return Ok(None);
    };
    let first = if first.as_f64().is_some() { Ok(first) } else { Err(not_a_number(&first)) };
    values.try_fold(first?, |total, value| add(&total, &value)).map(Some)
}
fn add(left: &Value, right: &Value) -> Result<Value> {
    let decimal = |value: &Value| match value {
        Value::Int(i) => Some(BigDecimal::from(*i)),
        Value::Decimal(d) => Some((**d).clone()),
        _ => None,
    };
    match (left, right) {
        (Value::Int(a), Value::Int(b)) => a.checked_add(*b).map(Value::Int),
        (Value::Decimal(_), _) | (_, Value::Decimal(_)) => decimal(left)
            .zip(decimal(right))
            .map(|(a, b)| Value::decimal(crate::value::decimal::add(&a, &b))),
        _ => left.as_f64().zip(right.as_f64()).map(|(a, b)| Value::Float(a + b)),
    }
    .ok_or_else(|| not_a_number(right))
}
fn not_a_number(value: &Value) -> AshError {
    AshError::unknown(format!("can not add up {value:?}"))
}
fn divide(left: &BigDecimal, right: &BigDecimal) -> BigDecimal {
    crate::value::decimal::divide(left, right).expect("there is at least one value")
}

// ---------------------------------------------------------------------------------- Writes

/// Remembers the position of a changeset in a bulk action on the record that was written for it.
pub fn put_bulk_metadata(record: &mut Record, changeset: &Changeset) {
    let private = &changeset.private;
    for (name, position) in [
        ("bulk_create_index", private.bulk_create),
        ("bulk_destroy_index", private.bulk_destroy),
        ("bulk_update_index", private.bulk_update),
    ] {
        if let Some(BulkPosition { index, reference }) = position {
            record.put_metadata(name, index);
            record.put_metadata("bulk_action_ref", reference);
            return;
        }
    }
}
/// The result of an update: the original data with the stored values of all attributes. Loaded
/// relationships and calculations are kept, metadata is not.
pub fn merge_written(data: &Record, written: Record) -> Record {
    let mut record = data.clone();
    for attribute in data.resource.attributes() {
        record.fields.insert(attribute.name, written.value(attribute.name));
    }
    record.metadata = written.metadata;
    record.state = written.state;
    record
}
/// Evaluates the atomics of an update against the stored record, casts the results like input, and
/// converts them to their stored form.
pub fn dump_atomics(changeset: &Changeset, stored: &Record) -> Result<Row> {
    let mut values = evaluate_atomics(&changeset.atomics, stored, changeset)?;
    for (name, value) in &mut values {
        if let Some(attribute) = stored.resource.attribute(*name) {
            let input = std::mem::take(value);
            *value = types::cast_input(&attribute.type_, input, &attribute.constraints)
                .map_err(|_| AshError::invalid_attribute(*name, error_message("is invalid")))?;
        }
    }
    dump_row(&values, stored.resource)
}
/// A record that a batch writes several times is returned as it is stored in the end, every time.
pub fn use_last_written<K: Hash + Eq>(records: &mut [Record], key: impl Fn(&Record) -> K) {
    if records.first().is_none_or(|record| record.resource.primary_key().is_empty()) {
        return;
    }
    let keys: Vec<K> = records.iter().map(key).collect();
    let last: HashMap<&K, usize> =
        keys.iter().enumerate().map(|(index, key)| (key, index)).collect();
    if last.len() == records.len() {
        return;
    }
    for (index, key) in keys.iter().enumerate() {
        if last[key] != index {
            records[index].fields = records[last[key]].fields.clone();
        }
    }
}
pub fn primary_key_taken(resource: Resource) -> AshError {
    AshError::invalid_changes(resource.primary_key(), "has already been taken")
}

/// The values that an upsert finds its record by. `None` when a key is `nil` and does not identify
/// anything, so that the record has to be created.
pub fn upsert_key_values(
    changeset: &Changeset,
    keys: &[Atom],
    identity: Option<&Identity>,
) -> Option<Vec<(Atom, Value)>> {
    let nils_identify = identity.is_some_and(|identity| identity.nils_distinct);
    if !nils_identify && keys.iter().any(|key| changeset.get_attribute(*key).is_nil()) {
        return None;
    }
    let value = |key: &Atom| match changeset.get_attribute(*key) {
        Value::Nil | Value::Bool(false) => {
            changeset.params.get_name(*key).cloned().unwrap_or(Value::Nil)
        }
        value => value,
    };
    Some(keys.iter().map(|key| (*key, value(key))).collect())
}
/// A filter for the records with these values that the base filter of the resource and the condition
/// of the identity admit.
pub fn key_filter(
    resource: Resource,
    values: &[(Atom, Value)],
    where_: Option<&Expr>,
) -> Result<Filter> {
    let equals = |(key, value): &(Atom, Value)| match value {
        Value::Nil => Expr::op("is_nil", Expr::field(*key), true),
        value => Expr::field(*key).eq(value),
    };
    let conditions = [resource.base_filter(), where_];
    let conditions = conditions.into_iter().flatten().cloned();
    let expr = values.iter().map(equals).chain(conditions).reduce(Expr::and);
    Filter::parse(resource, expr.unwrap_or(Expr::Value(Value::Bool(true))))
}
/// Whether the record that an upsert found matches the condition of the upsert.
/// `upsert_conflict(field)` refers to the values that the upsert would create.
pub fn matches_upsert_condition(changeset: &Changeset, found: &Record) -> Result<bool> {
    let Some(filter) = &changeset.filter else {
        return Ok(true);
    };
    let opts = EvalOpts {
        conflicting_upsert_values: Some(changeset.apply_attributes()?),
        ..Reader::from_changeset(changeset).eval_opts(changeset.resource)
    };
    let matches = runtime::filter_matches(vec![found.clone()], filter.expression.as_ref(), &opts)?;
    Ok(!matches.is_empty())
}
/// The result of an upsert whose condition did not match. The record is only returned from the
/// tenant of the changeset: an upsert on the primary key or an `all_tenants?` identity can conflict
/// with a record in another tenant.
pub fn skipped_upsert(changeset: &Changeset, mut found: Record) -> DlResult<Upserted> {
    let resource = changeset.resource;
    if let Some((attribute, tenant)) = crate::actions::helpers::upsert_tenant_filter(changeset) {
        let filter = Filter::parse(resource, Expr::field(attribute).eq(tenant))?;
        let reader = Reader { actor: None, ..Reader::from_changeset(changeset) };
        if !reader.matches(&found, Some(&filter))? {
            return Err(stale_record(resource, changeset.filter.as_ref()).into());
        }
    }
    found.put_metadata("upsert_skipped", true);
    Ok(Upserted::Skipped(Arc::new(move || Ok(Some(found.clone())))))
}

/// The changeset that updates the record that an upsert found. When update defaults are not to be
/// touched, or nothing is updated, they are only set when that was asked for explicitly.
pub fn changeset_for_upsert(changeset: &Changeset, keys: &[Atom], found: Record) -> Changeset {
    let resource = changeset.resource;
    let mut values = changeset.set_on_upsert(Some(keys));
    let update_defaults = resource.attributes().iter().filter(|a| a.update_default.is_some());
    if changeset.private.touch_update_defaults == Some(false) || values.is_empty() {
        let explicit = |name: &Atom| match &changeset.private.upsert_fields {
            Some(fields) => fields.contains(name),
            None => changeset.attributes.contains_key(name) && !changeset.defaults.contains(name),
        };
        let untouched: Vec<Atom> =
            update_defaults.map(|a| a.name).filter(|name| !explicit(name)).collect();
        values.retain(|(name, _)| !untouched.contains(name));
    } else {
        for attribute in update_defaults {
            if let Some(default) = &attribute.update_default
                && !values.iter().any(|(name, _)| *name == attribute.name)
            {
                values.push((attribute.name, default.resolve()));
            }
        }
    }
    let mut update = changeset.clone();
    update.attributes.clear();
    update.data = ChangesetData::Record(Box::new(found));
    update.filter = None;
    // As a create, so that values are also written when their type considers them equal.
    let mut update = update.force_change_attributes(values.into_iter().collect::<Map>());
    update.action_type = ActionType::Update;
    update
}
/// The changeset of a bulk upsert, with the options that the values to update depend on.
pub fn prepare_bulk_upsert(mut changeset: Changeset, options: &BulkCreateOptions) -> Changeset {
    let keys = options.upsert_keys.as_deref().unwrap_or_default();
    let fields = options
        .upsert_fields
        .as_ref()
        .map(|fields| Changeset::expand_upsert_fields(fields, changeset.resource, keys))
        .unwrap_or_default();
    changeset.private.upsert_fields = Some(fields);
    changeset.private.touch_update_defaults = Some(options.touch_update_defaults);
    changeset
}

// ---------------------------------------------------------------------------------- Messages

/// Describes a bulk create, for debug messages.
pub fn describe_bulk_create(count: usize, options: &BulkCreateOptions) -> String {
    if !options.upsert {
        return format!("Creating {count}");
    }
    let condition = match &options.upsert_condition {
        Some(expr) => format!("where {expr:?}"),
        None => String::new(),
    };
    let keys = options.upsert_keys.as_deref().unwrap_or_default();
    format!("Upserting {count} on {keys:?} {condition}, setting {:?}", options.upsert_fields)
}
/// The changes of a changeset, with long values cut off, for debug messages.
pub fn format_changes(changeset: &Changeset) -> String {
    const ITEMS: usize = 10;
    const LENGTH: usize = 36;
    let truncate = |text: String| match text.char_indices().nth(LENGTH + 3) {
        Some(_) => format!("{}...", text.chars().take(LENGTH).collect::<String>()),
        None => text,
    };
    let attributes =
        changeset.attributes.iter().map(|(name, value)| (*name, truncate(format!("{value:?}"))));
    let atomics = changeset
        .atomics
        .iter()
        .filter(|(name, _)| !changeset.attributes.contains_key(name))
        .map(|(name, expr)| (*name, format!("{expr:?}")));
    let mut changes: Vec<String> = attributes
        .chain(atomics)
        .take(ITEMS + 1)
        .map(|(name, value)| format!("{name}: {value}"))
        .collect();
    if changes.len() > ITEMS {
        changes[ITEMS] = "...".into();
    }
    format!("%{{{}}}", changes.join(", "))
}
