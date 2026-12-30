//! Aggregates over the records of a query.

use super::helpers::set_context_and_get_opts;
use super::read::{
    CalcScope, ReadAuthorization, add_aggregate_context, authorize_read,
    authorize_requested_aggregate, prepare_for_aggregate, require_requested_aggregate_tenants,
    restrict_to_tenant,
};
use crate::authorizer::FieldAccess;
use crate::data_layer::{self, Feature};
use crate::expr::RefField;
use crate::query::{Aggregate, AggregateOpts};
use crate::resource::{ActionType, AggregateKind, MultitenancyMode};
use crate::tracer::{self, SpanType, telemetry};
use crate::{AshError, Atom, Domain, ErrorKind, Map, Opts, Query, Resource, Result, Value, atom};
use indexmap::IndexMap;

/// An aggregate to compute.
pub enum Requested {
    Named(Atom, AggregateKind, AggregateOpts),
    Aggregate(Aggregate),
}
impl Requested {
    fn authorize(&self) -> bool {
        match self {
            Requested::Named(_, _, opts) => opts.authorize != Some(false),
            Requested::Aggregate(aggregate) => aggregate.authorize,
        }
    }
    /// The action to read with, when it is not the one of the query.
    fn read_action(&self, given: &Opts) -> Option<Atom> {
        match self {
            Requested::Named(_, _, opts) => opts.read_action.or(given.read_action).or(given.action),
            Requested::Aggregate(aggregate) => aggregate.read_action,
        }
    }
    fn name(&self) -> Value {
        match self {
            Requested::Named(name, ..) => Value::Atom(*name),
            Requested::Aggregate(aggregate) => aggregate.name.clone(),
        }
    }
    fn build(self, resource: Resource) -> Result<Aggregate> {
        match self {
            Requested::Named(name, kind, mut opts) => {
                opts.agg_name = Some(name);
                if opts.query.is_none() {
                    opts.query = Some(Box::new(Query::new(resource)));
                }
                Aggregate::new(resource, name, kind, vec![], opts)
            }
            Requested::Aggregate(aggregate) => Ok(aggregate),
        }
    }
}

/// Computes aggregates over the records of a query. The ones that are read with the same action,
/// and authorized in the same way, are computed together.
pub fn run(domain: Domain, query: Query, aggregates: Vec<Requested>, opts: Opts) -> Result<Map> {
    let mut query = query;
    query.domain = Some(domain);
    let (query, opts) = set_context_and_get_opts(Some(domain), query, opts)?;
    let mut groups: IndexMap<(bool, Atom), Vec<Requested>> = IndexMap::new();
    for aggregate in aggregates {
        let authorize = aggregate.authorize() && opts.authorize == Some(true);
        let action = aggregate
            .read_action(&opts)
            .or_else(|| query.action.as_ref().map(|action| action.name));
        let action = match action {
            Some(action) => action,
            None => query.resource.require_primary_action(ActionType::Read)?.name,
        };
        groups.entry((authorize, action)).or_default().push(aggregate);
    }
    let mut results = Map::new();
    for ((authorize, action), aggregates) in groups {
        let mut query = if query.validated_for_action == Some(action) {
            query.clone()
        } else {
            let mut read_opts = Opts::new();
            read_opts.actor = opts.actor.clone();
            read_opts.tenant = opts.tenant.clone();
            read_opts.authorize = opts.authorize;
            query.clone().for_read(action, Map::new(), read_opts)
        };
        query.domain = Some(domain);
        let resource = query.resource;
        let names = Value::list(aggregates.iter().map(Requested::name));
        let metadata = || {
            Map::new()
                .with(atom!("domain"), domain)
                .with(atom!("resource"), resource)
                .with(atom!("resource_short_name"), resource.short_name())
                .with(atom!("aggregates"), names.clone())
                .with(atom!("actor"), opts.actor.clone())
                .with(atom!("tenant"), opts.tenant.clone())
                .with(atom!("action"), action)
                .with(atom!("authorize?"), opts.authorize)
        };
        let short_name = domain.short_name();
        let event = ["ash", short_name.as_str(), "aggregate"];
        let group = tracer::span(
            &opts.tracer,
            SpanType::Action,
            || domain.span_name(resource, atom!("aggregate")),
            metadata,
            || telemetry::span(&event, metadata, || run_group(query, aggregates, &opts, authorize)),
        )?;
        results = results.merge(group);
    }
    Ok(results)
}

fn run_group(
    query: Query,
    aggregates: Vec<Requested>,
    opts: &Opts,
    authorize: bool,
) -> Result<Map> {
    let resource = query.resource;
    let mut group_opts = opts.clone();
    group_opts.authorize = Some(authorize);

    let query = restrict_to_tenant(query)?;
    let original = query.clone();
    let query = if authorize {
        // A check that is decided against the records never runs here, since none are read, so a
        // policy that needs one forbids the aggregate.
        let how = ReadAuthorization { no_check: true, ..Default::default() };
        authorize_read(query, opts.actor.as_ref(), &how)?.into_result()?
    } else {
        query
    };
    // Whoever may not read anything does not find out more about an invalid query.
    if let Some(error) = query.to_error() {
        return Err(error);
    }
    let query = prepare_for_aggregate(query, &original, &group_opts)?;
    let scope = CalcScope::of(&query, opts);
    let mut prepared = Vec::with_capacity(aggregates.len());
    for aggregate in aggregates {
        let aggregate = aggregate.build(resource)?;
        if !aggregate.relationship_path.is_empty() {
            return Err(path_not_supported(resource, &aggregate));
        }
        if !data_layer::can(resource, Feature::QueryAggregate(&aggregate.kind)) {
            return Err(AshError::new(ErrorKind::AggregatesNotSupported)
                .resource(resource)
                .with("feature", "using")
                .with("type", atom!("query_aggregate")));
        }
        let aggregate = add_aggregate_context(aggregate, Some(resource), &scope)?;
        require_requested_aggregate_tenants(&aggregate, &query)?;
        let aggregate = authorize_requested_aggregate(aggregate, &query, opts)?;
        prepared.push(if authorize && opts.authorize_fields == Some(true) {
            authorize_field(&query, aggregate, opts)?
        } else {
            aggregate
        });
    }

    let (bypassing, others): (Vec<_>, Vec<_>) =
        prepared.into_iter().partition(|a| a.multitenancy == Some(MultitenancyMode::Bypass));
    let mut results = Map::new();
    for (aggregates, bypass) in [(bypassing, true), (others, false)] {
        if aggregates.is_empty() {
            continue;
        }
        let mut query = query.clone();
        query.load.clear();
        query.load_through = Default::default();
        query.calculations.clear();
        query.aggregates.clear();
        query.select = None;
        query.page = None;
        query.lock = None;
        query.authorize_results.clear();
        if bypass {
            let private = Map::new().with(atom!("multitenancy"), atom!("bypass_all"));
            let shared = Map::new().with(atom!("private"), private);
            query = query.set_context(Map::new().with(atom!("shared"), shared));
        }
        let data_layer_query = query.data_layer_query()?;
        let group = data_layer::run_aggregate_query(data_layer_query, &aggregates, resource)?;
        results = results.merge(group);
    }
    Ok(results)
}

fn path_not_supported(resource: Resource, aggregate: &Aggregate) -> AshError {
    let related = resource.related(&aggregate.relationship_path);
    let related = related.map_or_else(|| "the related resource".to_owned(), |r| format!("{r:?}"));
    AshError::new(ErrorKind::InvalidQuery)
        .field(atom!("path"))
        .value(Value::list(aggregate.relationship_path.iter().copied()))
        .message(format!(
            "aggregate {:?} has a `path`, which is only supported for aggregates loaded on \
             records. To aggregate related records, run the aggregate against {related}, filtered \
             to the records you want.",
            aggregate.name
        ))
}

/// Applies the field policies to the field that an aggregate reads, since its result shows the
/// values of the field.
fn authorize_field(query: &Query, mut aggregate: Aggregate, opts: &Opts) -> Result<Aggregate> {
    let resource = query.resource;
    let name = match &aggregate.field {
        None => return Ok(aggregate),
        Some(RefField::Calculation(calculation)) => {
            calculation.name.as_atom().or(calculation.calc_name)
        }
        Some(field) => Some(field.name()),
    };
    let Some(name) = name.filter(|name| resource.field(*name).is_some()) else {
        return Ok(aggregate);
    };
    if resource.dsl.policies.field_policies.is_empty() {
        return Ok(aggregate);
    }
    let action = match aggregate.read_action {
        Some(action) => action,
        None => resource.require_primary_action(ActionType::Read)?.name,
    };
    let mut read_opts = Opts::new();
    read_opts.actor = opts.actor.clone();
    read_opts.tenant = opts.tenant.clone();
    read_opts.authorize = Some(true);
    read_opts.context = Some(query.context.clone());
    let subject = Query::new(resource).for_read(action, Map::new(), read_opts);
    let mut field_opts = Opts::new();
    field_opts.tenant = opts.tenant.clone();
    field_opts.domain = query.domain;
    field_opts.run_queries = Some(false);
    let actor = opts.actor.clone().unwrap_or(Value::Nil);
    let access = crate::can::evaluate_field_policies(subject.into(), &[name], actor, field_opts)?;
    match access.into_iter().find(|(field, _)| *field == name) {
        None | Some((_, FieldAccess::Allowed(true))) => Ok(aggregate),
        Some((_, FieldAccess::Allowed(false))) => Err(crate::authorizer::forbidden_error(vec![])),
        Some((_, FieldAccess::Filter(filter))) => {
            let base = aggregate.query.take().map_or_else(|| Query::new(resource), |q| *q);
            aggregate.query = Some(Box::new(base.filter(filter)));
            Ok(aggregate)
        }
    }
}
