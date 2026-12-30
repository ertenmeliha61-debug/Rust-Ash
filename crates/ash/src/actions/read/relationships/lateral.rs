//! Reading relationships with lateral joins: the destination is read once for each source record.

use super::parents::{join_relationship, needs_parent};
use super::query::{
    action_name, add_filter, apply_sort, options_of, resolve_filter, shared_context,
};
use super::relationship_limit;
use super::through::{self, last_relationship};
use crate::actions::read::related_authorization::trusted_filter;
use crate::actions::read::scope::{CalcScope, add_calc_context_to_query, is_internal};
use crate::actions::read::{LateralJoin, check_opts, check_query};
use crate::data_layer::{self, Feature, LateralJoinLink};
use crate::expr::{Operator, RefField};
use crate::filter::has_parent_expr;
use crate::resource::{MultitenancyStrategy, Relationship, RelationshipType, Resource};
use crate::{AshError, Atom, ErrorKind, Expr, Opts, Query, Record, Result, Value};
use std::sync::Arc;

/// Makes a related query a lateral join when it needs one.
pub(super) fn add_lateral_join(
    mut related: Query,
    query: &Query,
    relationship: &Arc<Relationship>,
    records: Option<&[Record]>,
) -> Result<Query> {
    if !needs_lateral_join(&related, query, relationship, records, true)? {
        return Ok(related);
    }
    let path = if relationship.through_path.is_some() {
        through_path(&related, query, relationship)?
    } else if relationship.type_ == RelationshipType::ManyToMany {
        match many_to_many_path(&related, query, relationship, records)? {
            Some(path) => path,
            None => return Ok(related),
        }
    } else {
        vec![LateralJoinLink {
            query: source_step(query),
            source_attribute: relationship.source_attribute(),
            destination_attribute: relationship.destination_attribute(),
            relationship: relationship.clone(),
        }]
    };
    related.private.read.lateral_join =
        Some(Arc::new(LateralJoin { root_data: records.unwrap_or_default().to_vec(), path }));
    Ok(related)
}

/// A query as a step of a lateral join: only the records that it is restricted to matter.
fn source_step(query: &Query) -> Query {
    let mut query = query.clone();
    query.load.clear();
    query.select = None;
    query.sort.clear();
    query.sort_input_indices.clear();
    query
}

/// Whether a lateral join is needed to load a relationship, or for `prefer_for_many_to_many`,
/// whether it is better to use one.
pub(super) fn needs_lateral_join(
    related: &Query,
    query: &Query,
    relationship: &Relationship,
    records: Option<&[Record]>,
    prefer_for_many_to_many: bool,
) -> Result<bool> {
    let refuse_parent = |reason: &str| {
        if needs_parent(relationship, related)? {
            return Err(AshError::framework(format!(
                "Found `parent_expr` in unsupported context: {reason}"
            )));
        }
        Ok(false)
    };
    if related.action.as_ref().is_some_and(|action| action.manual.is_some()) {
        return refuse_parent("manual actions");
    }
    let source = relationship.source();
    let resources = through::resources(relationship)?;
    let many_to_many = relationship.type_ == RelationshipType::ManyToMany;
    // The data layer of the destination runs the join, and the resources can have different ones.
    let joins = |resource: &Resource| data_layer::can(*resource, Feature::LateralJoin(&resources));
    if !joins(&source) || !resources.iter().all(joins) {
        return Ok(false);
    }
    if many_to_many && !is_unique_on_join(relationship, related, query) {
        return refuse_parent(
            "many to many relationships that don't have unique constraints on their join resource \
             attributes",
        );
    }
    if relationship.from_many {
        return Ok(true);
    }
    if relationship.manual.is_some() {
        return Ok(false);
    }
    // Only a lateral join applies the path.
    if relationship.through_path.is_some() {
        return Ok(true);
    }
    let is_plain = relationship.context.is_empty()
        && relationship.filter.is_none()
        && relationship.sort.is_none()
        && !relationship.is_many();
    let one_source = is_plain || records.is_none_or(|records| records.len() == 1);
    if related.limit == Some(1) && one_source && !many_to_many {
        return needs_parent(relationship, related);
    }
    if needs_parent(relationship, related)? {
        return Ok(true);
    }
    if prefer_for_many_to_many
        && many_to_many
        && data_layer::prefer_lateral_join_for_many_to_many(source)
    {
        return Ok(true);
    }
    let has_page = related.page.as_ref().is_some_and(|page| !page.disabled);
    Ok(related.limit.is_some() || related.offset != 0 || related.distinct.is_some() || has_page)
}

/// Whether there is at most one join record for each pair of records. Otherwise a lateral join would
/// return records twice.
fn is_unique_on_join(relationship: &Relationship, related: &Query, query: &Query) -> bool {
    let through = relationship.through();
    let mut keys = vec![
        relationship.source_attribute_on_join_resource(),
        relationship.destination_attribute_on_join_resource(),
    ];
    if related.tenant.is_some()
        && query.tenant.is_some()
        && through.multitenancy_strategy() == Some(MultitenancyStrategy::Attribute)
    {
        keys.extend(through.multitenancy_attribute());
    }
    let covered = |names: &[Atom]| names.iter().all(|name| keys.contains(name));
    covered(through.primary_key())
        || through.identities().iter().any(|identity| {
            let condition = identity.where_.as_ref();
            covered(&identity.keys) && condition.is_none_or(|c| only_requires_values(c, &keys))
        })
}
/// Whether a condition only says that some of the keys are not `nil`.
fn only_requires_values(condition: &Expr, keys: &[Atom]) -> bool {
    let is_key = |expr: &Expr| match expr {
        Expr::Ref(r) if r.relationship_path.is_empty() => match &r.field {
            RefField::Name(name) => keys.contains(name),
            RefField::Attribute(attribute) => keys.contains(&attribute.name),
            _ => false,
        },
        _ => false,
    };
    match condition {
        Expr::Bool(crate::expr::BoolOp::And, left, right) => {
            only_requires_values(left, keys) && only_requires_values(right, keys)
        }
        Expr::Op(op) if op.op == Operator::IsNil => op.right.is_false() && is_key(&op.left),
        Expr::Not(inner) => match &**inner {
            Expr::Call(call) if call.name == "is_nil" => call.args.first().is_some_and(is_key),
            Expr::Op(op) if op.op == Operator::IsNil => op.right.is_true() && is_key(&op.left),
            _ => false,
        },
        _ => false,
    }
}

// ---------------------------------------------------------------------------------- Many to many

/// The way through the join resource. `None` when the join records have to be read first, because
/// they have to be authorized one by one.
fn many_to_many_path(
    related: &Query,
    query: &Query,
    relationship: &Arc<Relationship>,
    records: Option<&[Record]>,
) -> Result<Option<Vec<LateralJoinLink>>> {
    let join = join_relationship(relationship)?;
    let through = relationship.through();
    let to_source = relationship.source_attribute_on_join_resource();
    let to_destination = relationship.destination_attribute_on_join_resource();

    let mut step = Query::new(through);
    if let Some(filter) = &join.filter {
        let source = vec![relationship.source()];
        step = add_filter(step, trusted_filter(through, filter, &source), source);
    }
    step.private.accessing_from = Some((relationship.source(), join.name));
    step.private.internal = is_internal(query);
    let domain = join.domain.map(|d| d.get()).or(related.domain);
    let step = step
        .set_context(shared_context(query))
        .for_read(
            action_name(&join)?,
            join.read_action_arguments.clone(),
            options_of(query, domain, query.tenant.clone()),
        )
        .select_fields(&[to_source, to_destination]);
    let mut step = resolve_filter(step, query, relationship.source())?;
    if let Some(error) = step.to_error() {
        return Err(error.at_path(&[Value::Atom(join.name)]));
    }

    if query.private.authorize == Some(true) && !through.authorizers().is_empty() {
        // A check that is decided against the join records can not run in the data layer. When the
        // lateral join is only preferred, the join records are read first instead, by a read that
        // runs the check.
        let can_read_first = !needs_lateral_join(related, query, relationship, records, false)?;
        let mut opts = check_opts();
        opts.base_query = Some(Box::new(step.clone()));
        opts.no_check = Some(true);
        if can_read_first {
            opts.on_must_pass_strict_check = Some(read_first_marker());
        }
        step = match check_query(step, query.private.actor.as_ref(), opts) {
            Ok(step) => step,
            Err(error) if can_read_first && is_read_first_marker(&error) => return Ok(None),
            Err(error) => return Err(error.at_path(&[Value::Atom(join.name)])),
        };
        let scope = CalcScope::of(&step, &options_of(query, step.domain, None));
        step = add_calc_context_to_query(step, &scope)?;
    }
    Ok(Some(vec![
        LateralJoinLink {
            query: source_step(query),
            source_attribute: relationship.source_attribute(),
            destination_attribute: to_source,
            relationship: relationship.clone(),
        },
        LateralJoinLink {
            query: source_step(&step),
            source_attribute: to_destination,
            destination_attribute: relationship.destination_attribute(),
            relationship: join,
        },
    ]))
}
fn read_first_marker() -> AshError {
    AshError::new(ErrorKind::InitialDataRequired).with("source", crate::atom!("read_join_records"))
}
fn is_read_first_marker(error: &AshError) -> bool {
    error.find(ErrorKind::InitialDataRequired).is_some_and(|error| {
        error.get("source") == Some(&Value::Atom(crate::atom!("read_join_records")))
    })
}

// ---------------------------------------------------------------------------------------- Through

fn through_path(
    related: &Query,
    query: &Query,
    relationship: &Arc<Relationship>,
) -> Result<Vec<LateralJoinLink>> {
    let path = relationship.through_path.as_deref().unwrap_or_default();
    let steps = through::steps(relationship.source(), path)?;
    let mut links = Vec::with_capacity(steps.len());
    for (index, step) in steps.iter().enumerate() {
        // Each hop after the first one starts from the records that the previous one arrived at, so
        // they are read the way the relationship that arrives at them reads.
        let source = match index.checked_sub(1).map(|previous| &steps[previous].relationship) {
            None => source_step(query),
            Some(arriving) => {
                let accessing = (arriving.source(), arriving.name);
                let step = step_query(arriving, query, related, accessing)?;
                authorize_step(step, query, arriving.name)?
            }
        };
        links.push(LateralJoinLink {
            query: source,
            source_attribute: step.hop.source_attribute(),
            destination_attribute: step.hop.destination_attribute(),
            relationship: step.hop.clone(),
        });
    }
    links.extend(destination_step(related, query, relationship)?);
    Ok(links)
}

/// A filter that uses `parent(..)`, or a limit, on the last relationship of the path applies to
/// each record that the destination is reached from. So the destination is joined to itself by
/// primary key. That step is authorized the way the destination is, so that a limit keeps records
/// that can be read.
fn destination_step(
    related: &Query,
    query: &Query,
    relationship: &Arc<Relationship>,
) -> Result<Option<LateralJoinLink>> {
    let Some(last) = last_relationship(relationship)? else { return Ok(None) };
    if !last.filter.as_ref().is_some_and(has_parent_expr)
        && relationship_limit(&last).is_none()
        && last.offset.is_none()
    {
        return Ok(None);
    }
    let destination = last.destination();
    let [primary_key] = destination.primary_key() else {
        return Err(AshError::framework(format!(
            "`{:?}.{}` has a limit or a filter that uses `parent/1`, which isn't supported at the \
             end of the through path of `{:?}.{}` because {destination:?} has a composite primary \
             key.",
            last.source(),
            last.name,
            relationship.source(),
            relationship.name
        )));
    };
    let mut hop = Relationship::belongs_to(last.name, destination);
    hop.source = destination.name();
    hop.source_attribute = Some(*primary_key);
    hop.destination_attribute = Some(*primary_key);
    hop.domain = last.domain;
    let accessing = (relationship.source(), relationship.name);
    let step = step_query(&last, query, related, accessing)?;
    Ok(Some(LateralJoinLink {
        query: authorize_step(step, query, relationship.name)?,
        source_attribute: *primary_key,
        destination_attribute: *primary_key,
        relationship: Arc::new(hop),
    }))
}

/// The query for the records that a relationship arrives at, partway along a path.
fn step_query(
    relationship: &Relationship,
    query: &Query,
    related: &Query,
    accessing_from: (Resource, Atom),
) -> Result<Query> {
    let mut step = Query::new(relationship.destination()).set_tenant(query.tenant.clone());
    step.private.accessing_from = Some(accessing_from);
    step.private.internal = is_internal(query);
    let domain = relationship.domain.map(|d| d.get()).or(related.domain);
    let mut step =
        step.set_context(shared_context(query)).set_context(relationship.context.clone()).for_read(
            action_name(relationship)?,
            relationship.read_action_arguments.clone(),
            options_of(query, domain, query.tenant.clone()),
        );
    if let Some(filter) = &relationship.filter {
        let source = vec![relationship.source()];
        let filter = trusted_filter(relationship.destination(), filter, &source);
        step = add_filter(step, filter, source);
    }
    let mut step = source_step(&resolve_filter(step, query, relationship.source())?);
    // The sort of a step only decides which records its limit or offset keeps.
    let limit = relationship_limit(relationship);
    if limit.is_some() || relationship.offset.is_some() {
        step = apply_sort(step, relationship)?.limit(limit);
        if let Some(offset) = relationship.offset {
            step = step.offset(offset);
        }
    }
    step.to_error().map_or(Ok(step), Err)
}
/// The step is read in the data layer as part of the lateral join, so a check that is decided
/// against its records can not run, and forbids the load.
fn authorize_step(step: Query, query: &Query, path: Atom) -> Result<Query> {
    if query.private.authorize != Some(true) || step.resource.authorizers().is_empty() {
        return Ok(step);
    }
    let mut opts: Opts = check_opts();
    opts.base_query = Some(Box::new(step.clone()));
    opts.no_check = Some(true);
    check_query(step, query.private.actor.as_ref(), opts)
        .map_err(|error| error.at_path(&[Value::Atom(path)]))
}
