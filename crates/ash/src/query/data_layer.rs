//! Translating a query for the data layer, and running it in memory.

use super::*;
use crate::actions::helpers;
use crate::data_layer::{self as dl, DlQuery};
use crate::expr::EvalOpts;
use crate::filter::runtime::filter_matches;
use crate::load::LoadItem;
use crate::resource::MultitenancyStrategy;
use crate::sort::runtime::{runtime_distinct, runtime_sort};
use crate::{ErrorKind, Expr, Opts};

/// Options of [`Query::data_layer_query_with`].
#[derive(Clone, Default)]
pub struct DataLayerQueryOpts {
    /// Continue with this query instead of an empty one.
    pub initial_query: Option<DlQuery>,
    /// Calculations that the data layer does, with the expression to use.
    pub calculations: Vec<(QueryCalculation, Expr)>,
    /// The caller runs the checks in `authorize_results` on the records. A query that has any
    /// can not be translated otherwise.
    pub runs_authorize_results: bool,
    /// Do not call [`DataLayer::return_query`](crate::data_layer::DataLayer::return_query), for
    /// queries that are not run as they are.
    pub skip_return_query: bool,
    /// Do not call the `modify_query` function of the action.
    pub skip_modify_query: bool,
    /// Only check that the data layer supports the filter, without applying it.
    pub only_validate_filter: bool,
    /// The part before this one in a combination query.
    pub previous_combination: Option<DlQuery>,
}

impl Query {
    /// The query for the data layer, with everything applied (`data_layer_query/2`).
    pub fn data_layer_query(&self) -> Result<DlQuery> {
        self.data_layer_query_with(DataLayerQueryOpts::default())
    }
    pub fn data_layer_query_with(&self, opts: DataLayerQueryOpts) -> Result<DlQuery> {
        if let Some(error) = self.to_error() {
            return Err(error);
        }
        if !self.authorize_results.is_empty() && !opts.runs_authorize_results {
            return Err(AshError::new(ErrorKind::AssumptionFailed).message(format!(
                "A query for {:?} with authorization checks that have to be run against its \
                 results was turned into a data layer query by a caller that does not run them.\n",
                self.resource
            )));
        }
        let resource = self.resource;
        if let Some(as_of) = &self.as_of {
            as_of.read_instant()?;
        }
        let mut context = dl::query_context(self);
        if let Some(action) = &self.action {
            context.put("action", action.name);
        }
        let mut data_layer = match context.get_atom("data_layer") {
            Some(Value::Map(data_layer)) => (**data_layer).clone(),
            _ => Map::new(),
        };
        if let Some(previous) = opts.previous_combination {
            data_layer.put("previous_combination", Value::opaque(previous));
        }

        let query = match opts.initial_query {
            Some(query) => query,
            None if self.combination_of.is_empty() => dl::resource_to_query(resource, self.domain),
            None => {
                let (query, combination_context) = self.combined_query()?;
                data_layer = data_layer.merge(combination_context);
                query
            }
        };
        context.put("data_layer", data_layer);

        let query = dl::set_context(resource, query, &context)?;
        let query = self.apply_tenant(query)?;
        let query = self.apply_as_of(query)?;
        let query = dl::select(query, self.select.as_deref(), resource)?;
        let query = dl::sort(query, &self.sort, resource)?;
        let distinct_sort = (!self.distinct_sort.is_empty()).then_some(&self.distinct_sort);
        let query = dl::distinct_sort(query, distinct_sort, resource)?;
        let aggregates = self.aggregates.values().cloned().collect();
        let query = dl::add_aggregates(query, aggregates, resource)?;
        let query = if opts.only_validate_filter {
            dl::filter(query.clone(), self.filter.as_ref(), resource)?;
            query
        } else {
            dl::filter(query, self.filter.as_ref(), resource)?
        };
        let query = dl::add_calculations(query, opts.calculations, resource)?;
        let query = dl::distinct(query, self.distinct.as_ref(), resource)?;
        let query = dl::limit(query, self.limit, resource)?;
        let query = dl::offset(query, Some(self.offset), resource)?;
        let query = dl::lock(query, self.lock.as_ref(), resource)?;
        let query = if opts.skip_return_query { query } else { dl::return_query(query, resource)? };
        match self.action.as_ref().and_then(|action| action.modify_query.as_ref()) {
            Some(modify) if !opts.skip_modify_query => modify(self, query),
            _ => Ok(query),
        }
    }
    fn apply_tenant(&self, query: DlQuery) -> Result<DlQuery> {
        match &self.to_tenant {
            Some(tenant)
                if self.resource.multitenancy_strategy() == Some(MultitenancyStrategy::Context) =>
            {
                Ok(dl::set_tenant(self.resource, query, tenant)?)
            }
            _ => Ok(query),
        }
    }
    fn apply_as_of(&self, query: DlQuery) -> Result<DlQuery> {
        match &self.as_of {
            Some(as_of)
                if self.resource.is_temporal() && dl::can(self.resource, dl::Feature::Temporal) =>
            {
                Ok(dl::set_as_of(self.resource, query, as_of.read_instant()?)?)
            }
            _ => Ok(query),
        }
    }

    /// The combined query of all combinations, and what the data layer has to know about them.
    fn combined_query(&self) -> Result<(DlQuery, Map)> {
        let resource = self.resource;
        let mut base = Query::new(resource);
        base.domain = self.domain;
        let base =
            base.set_tenant(self.tenant.clone()).set_context(self.context.clone()).set_context(
                Map::new().with("data_layer", Map::new().with("combination_query?", true)),
            );
        let base = Query { private: self.private.clone(), as_of: self.as_of.clone(), ..base };

        let mut parts = Vec::with_capacity(self.combination_of.len());
        let mut previous: Option<DlQuery> = None;
        let mut fieldset = vec![];
        for (index, combination) in self.combination_of.iter().enumerate() {
            let select = match &combination.select {
                Some(select) => select.clone(),
                None => resource.selected_by_default_attribute_names(),
            };
            let mut query = base
                .clone()
                .limit(combination.limit)
                .offset(combination.offset)
                .select_fields(&select);
            if let Some(filter) = &combination.filter {
                query = query.filter(filter.clone());
            }
            if let Some(sort) = &combination.sort {
                query = query.sort(sort.clone());
            }
            if index == 0 {
                // What the first part selects decides: selecting always adds some attributes.
                fieldset = query.select.clone().unwrap_or_default();
                fieldset.extend(combination.calculations.keys().copied());
                let mut seen = HashSet::new();
                fieldset.retain(|name| seen.insert(*name));
            }
            let calculations = combination
                .calculations
                .iter()
                .map(|(name, calculation)| {
                    let expr = crate::resource::calculation::expression(
                        &*calculation.module,
                        &calculation.context,
                    );
                    let named = QueryCalculation {
                        name: Value::Atom(*name),
                        load: None,
                        ..calculation.clone()
                    };
                    (named, expr)
                })
                .collect();
            let part = query.data_layer_query_with(DataLayerQueryOpts {
                calculations,
                previous_combination: previous.take(),
                ..Default::default()
            })?;
            previous = Some(part.clone());
            parts.push((combination.type_, part));
        }
        let query = dl::combination_of(parts, resource, self.domain)?;
        let context = Map::new()
            .with("previous_combination", previous.map(Value::opaque))
            .with("combination_of_queries?", true)
            .with("combination_fieldset", fieldset);
        Ok((query, context))
    }

    /// Runs filter, sort, distinct, offset and limit over records in memory, and loads what the
    /// query loads. The `actor`, `tenant`, `authorize`, `domain` and `record` (the parent) options
    /// are used.
    pub fn apply_to(&self, records: Vec<Record>, opts: impl Into<Opts>) -> Result<Vec<Record>> {
        let opts = opts.into();
        let domain = self
            .domain
            .or_else(|| self.resource.domain())
            .or(opts.domain)
            .or_else(|| helpers::maybe_embedded_domain(self.resource))
            .ok_or_else(|| {
                AshError::framework(format!(
                    "Could not determine domain for {self:?}, please provide the `:domain` option."
                ))
            })?;
        let tenant = opts.tenant.clone().or_else(|| self.tenant.clone());
        let sort_opts = EvalOpts {
            resource: Some(self.resource),
            domain: Some(domain),
            tenant: tenant.clone(),
            as_of: self.as_of.clone(),
            ..Default::default()
        };
        let filter_opts = EvalOpts {
            actor: opts.actor.clone().or_else(|| self.private.actor.clone()),
            parent: opts.record.iter().map(|record| (**record).clone()).collect(),
            context: self.context.clone(),
            ..sort_opts.clone()
        };

        let filter = self.filter.as_ref().and_then(|filter| filter.expression.as_ref());
        let mut records = filter_matches(records, filter, &filter_opts)?;
        if let Some(distinct) = &self.distinct {
            let sort = if self.distinct_sort.is_empty() { &self.sort } else { &self.distinct_sort };
            records = runtime_sort(records, sort, &sort_opts)?;
            records = runtime_distinct(records, distinct, &sort_opts)?;
        }
        records = runtime_sort(records, &self.sort, &sort_opts)?;
        if self.offset > 0 {
            records.drain(..self.offset.min(records.len()));
        }
        if let Some(limit) = self.limit {
            records.truncate(limit);
        }

        // What was not given is taken from this query.
        let load_opts = Opts {
            domain: Some(domain),
            actor: opts.actor,
            tenant: opts.tenant,
            authorize: opts.authorize,
            reuse_values: Some(true),
            ..Default::default()
        };
        crate::load_query(records, self.clone(), load_opts)
    }

    /// Checks loads without adding them (`Ash.Query.validate_load/2`): every one must be a
    /// relationship to a resource that can be read. Returns the problems.
    pub fn validate_load(&self, load: impl Into<LoadStatement>) -> Vec<AshError> {
        validate_load(self.resource, &load.into(), &mut vec![])
    }
}

fn validate_load(resource: Resource, load: &LoadStatement, path: &mut Vec<Atom>) -> Vec<AshError> {
    use crate::resource::{ActionType, RelationshipType};
    let load_path = |path: &[Atom]| Value::from(path);
    let mut errors = vec![];
    for item in load.iter() {
        let relationship = item.name().and_then(|name| resource.relationship(name));
        let Some(relationship) = relationship else {
            errors.push(
                AshError::new(ErrorKind::NoSuchRelationshipLoad)
                    .resource(resource)
                    .with("relationship", item.name())
                    .with("load_path", load_path(path)),
            );
            continue;
        };
        let destination = relationship.destination();
        let through =
            (relationship.type_ == RelationshipType::ManyToMany).then(|| relationship.through());
        let unreadable = [Some(destination), through]
            .into_iter()
            .flatten()
            .find(|resource| resource.primary_action(ActionType::Read).is_none());
        if let Some(unreadable) = unreadable {
            errors.push(
                AshError::new(ErrorKind::NoReadAction)
                    .resource(unreadable)
                    .with("when", format!("loading relationship {}", relationship.name)),
            );
            continue;
        }
        let LoadItem::Field { nested, query, .. } = item else { continue };
        if let Some(query) = query {
            let limited = query.limit.is_some() || query.offset != 0;
            if query.resource != destination || (relationship.manual.is_some() && limited) {
                errors.push(
                    AshError::new(ErrorKind::InvalidLoadQuery)
                        .resource(resource)
                        .with("relationship", relationship.name)
                        .with("query", Value::opaque((**query).clone()))
                        .with("load_path", load_path(path)),
                );
                continue;
            }
        }
        path.push(relationship.name);
        if let Some(query) = query {
            let at: Vec<Value> = path.iter().rev().map(|name| Value::Atom(*name)).collect();
            errors.extend(query.errors.iter().map(|error| error.clone().at_path(&at)));
        }
        errors.extend(validate_load(destination, nested, path));
        path.pop();
    }
    errors
}
