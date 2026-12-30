//! Finding out where calculations run, and loading what they depend on.

use super::dependencies::{self, Usage, is_dependency};
use crate::actions::read::scope::{
    CalcScope, add_calc_context_to_expr, is_internal, parent_stack, same_calculation, same_module,
};
use crate::data_layer::{self, Feature};
use crate::expr::{EvalOpts, RefField, eval, function::Evaluated};
use crate::filter::unstable::unstable_storage_refs;
use crate::filter::{HydrateContext, hydrate_refs, list_refs, used_calculation_refs};
use crate::load::{LoadItem, LoadStatement, LoadedOpts, loaded};
use crate::query::{Aggregate, QueryCalculation};
use crate::resource::calculation::builtins::{
    FetchAgg, FetchCalc, Literal, LoadRelationship, RuntimeExpression,
};
use crate::resource::calculation::expression;
use crate::resource::info::Field;
use crate::resource::{Relationship, Resource};
use crate::types::{self, MergeLoadContext, RewriteTarget, StorageStability, TypeRef};
use crate::{
    AshError, Atom, Domain, ErrorKind, Expr, Keyword, Map, Opts, Query, Record, Result, Value, kw,
};
use std::collections::HashMap;
use std::sync::Arc;

/// The calculations of a query by where they run, and the query with everything that they need.
pub(in crate::actions::read) struct Split {
    pub query: Query,
    pub at_runtime: Vec<QueryCalculation>,
    pub in_query: Vec<QueryCalculation>,
}

/// Decides for every calculation of a query whether the data layer can do it, or whether it can
/// already be evaluated, and adds what the ones that run in memory need. `initial_data` are the
/// records that are loaded on, if any.
pub(in crate::actions::read) fn split_and_load(
    mut query: Query,
    missing_primary_keys: bool,
    initial_data: Option<&[Record]>,
    reuse_values: bool,
    authorize: bool,
) -> Result<Split> {
    if query.calculations.is_empty() {
        return Ok(Split { query, at_runtime: vec![], in_query: vec![] });
    }
    let can_run_in_query =
        !missing_primary_keys && data_layer::can(query.resource, Feature::ExpressionCalculation);
    let mut loader = Loader {
        initial_data: initial_data.map(|records| InitialData::new(records, reuse_values)),
        reuse_values,
        authorize,
        domain: query.domain,
        fits_query: HashMap::new(),
    };
    for calculation in query.calculations.values().cloned().collect::<Vec<_>>() {
        let dependent = Dependent {
            name: calculation.name.clone(),
            load: calculation.load,
            source: Some(calculation.name.clone()),
            strict: true,
            relationship_path: vec![],
            authorize_relationships: false,
            checked: vec![],
        };
        query = loader.load_requirements(query, &calculation, &dependent);
    }
    if let Some(error) = query.to_error() {
        return Err(error);
    }

    let mut split = Split { at_runtime: vec![], in_query: vec![], query };
    for calculation in split.query.calculations.values().cloned().collect::<Vec<_>>() {
        if !calculation.module.has_expression() {
            split.at_runtime.push(calculation);
            continue;
        }
        let expr = resolved_expression(&calculation, &split.query)?;
        if let Some(evaluated) = loader.evaluate(&expr, split.query.resource, &calculation) {
            split.at_runtime.push(evaluated);
        } else if can_run_in_query {
            if loader.fits_query(&calculation, &split.query, &[])? {
                split.in_query.push(calculation);
            } else {
                split.at_runtime.push(calculation);
            }
        } else if calculation.module.has_calculate()
            && calculation.module.name() != "Ash.Resource.Calculation.Expression"
        {
            split.at_runtime.push(calculation);
        } else {
            split.at_runtime.push(QueryCalculation {
                module: Arc::new(RuntimeExpression { expr }),
                required_loads: LoadStatement::default(),
                select: vec![],
                ..calculation
            });
        }
    }
    Ok(split)
}

/// The expression of a calculation with its templates filled in and its names resolved. Keeps the
/// names when they can not be resolved.
fn resolved_expression(calculation: &QueryCalculation, query: &Query) -> Result<Expr> {
    let expr = filled_expression(calculation, query)?;
    match resolve(&expr, calculation, query) {
        Ok(resolved) => Ok(resolved),
        Err(_) => Ok(expr),
    }
}
fn calculation_scope(calculation: &QueryCalculation, query: &Query) -> CalcScope {
    let context = &calculation.context;
    CalcScope {
        actor: context.actor.clone(),
        authorize: context.authorize == Some(true),
        tenant: context.tenant.clone(),
        tracer: context.tracer.clone(),
        domain: query.domain,
        parent_stack: parent_stack(query),
        source_context: query.context.clone(),
        internal: is_internal(query),
        ..Default::default()
    }
}
fn filled_expression(calculation: &QueryCalculation, query: &Query) -> Result<Expr> {
    let context = &calculation.context;
    let scope = CalcScope {
        tenant: query.to_tenant.clone(),
        source_context: context.source_context.clone(),
        ..calculation_scope(calculation, query)
    };
    scope.fill(&expression(&*calculation.module, context), &context.arguments)
}
fn resolve(expr: &Expr, calculation: &QueryCalculation, query: &Query) -> Result<Expr> {
    let context = HydrateContext {
        source_context: Some(query.context.clone()),
        ..HydrateContext::new(query.resource)
    };
    let scope = calculation_scope(calculation, query);
    add_calc_context_to_expr(&hydrate_refs(expr, &context)?, Some(query.resource), &scope)
}

/// Adds everything that `right` loads to `left`, on behalf of a calculation. What is already loaded
/// in another way gets another name, see [`all_rewrites`](super::all_rewrites).
pub fn merge_query_load(left: Query, right: &Query, context: &MergeLoadContext) -> Result<Query> {
    let mut loader = Loader {
        initial_data: None,
        reuse_values: context.reuse_values,
        authorize: context.authorize,
        domain: context.domain,
        fits_query: HashMap::new(),
    };
    let dependent = Dependent {
        name: context.calc_name.clone(),
        load: context.calc_load,
        source: None,
        strict: context.strict_loads,
        relationship_path: context.relationship_path.clone(),
        authorize_relationships: context.authorize_relationships,
        checked: vec![],
    };
    let merged = loader.merge(left, right, &dependent);
    merged.to_error().map_or(Ok(merged), Err)
}

/// The records that are loaded on.
struct InitialData<'a> {
    records: &'a [Record],
    /// The same as a value. Only when loaded values are reused.
    value: Option<Value>,
}
impl<'a> InitialData<'a> {
    fn new(records: &'a [Record], reuse_values: bool) -> Self {
        InitialData { records, value: reuse_values.then(|| Value::list(records.iter())) }
    }
}

struct Loader<'a> {
    initial_data: Option<InitialData<'a>>,
    reuse_values: bool,
    authorize: bool,
    domain: Option<Domain>,
    /// Whether the data layer can do a calculation, by the path to its query and its name.
    fits_query: HashMap<(Vec<Atom>, Value), bool>,
}

/// The calculation that something is loaded for.
#[derive(Clone)]
struct Dependent {
    /// The name and field of the calculation at the top, that the rewrites are for.
    name: Value,
    load: Option<Atom>,
    /// The calculation of the same query that needs it.
    source: Option<Value>,
    /// Whether relationships only select what is asked for.
    strict: bool,
    /// The path to the query from the one that the calculation is in.
    relationship_path: Vec<Atom>,
    /// Whether relationships are loaded with authorization.
    authorize_relationships: bool,
    /// The calculations on the way here, as they may depend on themselves.
    checked: Vec<QueryCalculation>,
}
impl Dependent {
    fn usage(&self, target: RewriteTarget) -> Usage {
        Usage { target, calc_name: self.name.clone(), calc_load: self.load }
    }
    fn at(&self, relationship: Atom) -> Self {
        let mut dependent = self.clone();
        dependent.relationship_path.push(relationship);
        dependent.source = None;
        dependent.checked.clear();
        dependent
    }
}

impl Loader<'_> {
    /// Evaluates a calculation right away, if its expression only needs what is there already.
    fn evaluate(
        &self,
        expr: &Expr,
        resource: Resource,
        calculation: &QueryCalculation,
    ) -> Option<QueryCalculation> {
        let literal = |value: Value, precomputed: bool| QueryCalculation {
            module: Arc::new(Literal { value, precomputed }),
            required_loads: LoadStatement::default(),
            select: vec![],
            ..calculation.clone()
        };
        let mut opts = EvalOpts {
            resource: Some(resource),
            unknown_on_unknown_refs: true,
            context: calculation.context.source_context.clone(),
            ..Default::default()
        };
        let Some(data) = &self.initial_data else {
            let depends_on_row = expr.any(&mut |node| {
                matches!(node, Expr::Ref(_) | Expr::Exists(_) | Expr::Parent(_) | Expr::Custom(_))
            });
            if depends_on_row {
                return None;
            }
            return match eval(expr, &opts) {
                Ok(Evaluated::Known(value)) => Some(literal(value, false)),
                _ => None,
            };
        };
        let refs = list_refs(expr, true, true);
        let is_available = if self.reuse_values {
            refs.iter().all(|reference| {
                let leaf = match &reference.field {
                    RefField::Name(name) => LoadItem::from(*name),
                    RefField::Attribute(attribute) => LoadItem::from(attribute.name),
                    RefField::Calculation(calculation) => LoadItem::from((**calculation).clone()),
                    RefField::Aggregate(aggregate) => LoadItem::from((**aggregate).clone()),
                };
                self.is_loaded(&reference.relationship_path, leaf, true)
            })
        } else {
            refs.is_empty()
        };
        if !is_available {
            return None;
        }
        let is_expression = calculation.module.name() == "Ash.Resource.Calculation.Expression";
        if self.reuse_values && !is_expression && calculation.module.has_calculate() {
            return Some(calculation.clone());
        }
        let mut values = Vec::with_capacity(data.records.len());
        for record in data.records {
            opts.record = Some(record.clone());
            match eval(expr, &opts) {
                Ok(Evaluated::Known(value)) => values.push(value),
                _ => return None,
            }
        }
        Some(literal(Value::list(values), true))
    }

    /// Whether the records that are loaded on have a value that can be used again.
    fn is_loaded(&self, path: &[Atom], item: LoadItem, strict: bool) -> bool {
        let Some(value) = self.initial_data.as_ref().and_then(|data| data.value.as_ref()) else {
            return false;
        };
        let load = LoadStatement::at_path(path, LoadStatement(vec![item]));
        loaded(value, &load, &LoadedOpts { strict, request: true, ..Default::default() })
    }
    fn is_reusable(&self, dependent: &Dependent, item: LoadItem) -> bool {
        self.reuse_values && self.is_loaded(&dependent.relationship_path, item, false)
    }

    /// Whether the data layer can do a calculation (`should_be_in_expression?`).
    /// `path` leads to the query from the one that is split.
    fn fits_query(
        &mut self,
        calculation: &QueryCalculation,
        query: &Query,
        path: &[Atom],
    ) -> Result<bool> {
        if !calculation.module.has_expression() {
            return Ok(false);
        }
        let key = (path.to_vec(), calculation.name.clone());
        if let Some(known) = self.fits_query.get(&key) {
            return Ok(*known);
        }
        let expr = filled_expression(calculation, query)?;
        let expr = resolve(&expr, calculation, query).map_err(|error| {
            error.bread_crumb(format!("Building expression for calculation: {calculation:?}"))
        })?;
        let unstable = unstable_storage_refs(&expr);
        let is_opaque = |reference: &&crate::expr::Ref| match &reference.field {
            RefField::Attribute(attribute) => {
                types::storage_stability(&attribute.type_, &attribute.constraints)
                    == StorageStability::Opaque
            }
            _ => false,
        };
        if let Some(reference) = unstable.iter().find(is_opaque) {
            return Err(AshError::new(ErrorKind::InvalidExpression)
                .with("expression", Value::expr(expr.clone()))
                .message(format!(
                    "{} cannot be referenced, except in is_nil checks, because its values cannot \
                     be read",
                    reference.name()
                )));
        }
        let fits = unstable.is_empty()
            && used_calculation_refs(&expr).iter().all(|reference| match &reference.field {
                RefField::Calculation(used) => used.module.has_expression(),
                _ => true,
            });
        self.fits_query.insert(key, fits);
        Ok(fits)
    }

    fn load_requirements(
        &mut self,
        query: Query,
        calculation: &QueryCalculation,
        dependent: &Dependent,
    ) -> Query {
        if dependent.checked.iter().any(|checked| same_module(checked, calculation)) {
            return query;
        }
        match self.fits_query(calculation, &query, &dependent.relationship_path) {
            Err(error) => return query.add_error(error),
            Ok(true) => return query,
            Ok(false) => {}
        }
        let mut dependent = dependent.clone();
        dependent.name = calculation.name.clone();
        dependent.load = calculation.load;
        dependent.source = Some(calculation.name.clone());
        dependent.strict = calculation.module.strict_loads();
        dependent.authorize_relationships = self.authorize && calculation.authorize;
        dependent.checked.push(calculation.clone());
        let mut requirements = calculation.required_loads.clone();
        requirements.extend(LoadStatement::from(calculation.select.clone()));
        self.load_all(query, requirements, &dependent)
    }
    fn load_all(
        &mut self,
        query: Query,
        requirements: LoadStatement,
        dependent: &Dependent,
    ) -> Query {
        requirements
            .into_iter()
            .fold(query, |query, requirement| self.load_one(query, requirement, dependent))
    }
    fn merge(&mut self, left: Query, right: &Query, dependent: &Dependent) -> Query {
        let mut requirements = right.load_statement();
        let selected = match &right.select {
            None if !dependent.strict => right.resource.attribute_names(),
            select => select.clone().unwrap_or_default(),
        };
        requirements.extend(LoadStatement::from(selected));
        self.load_all(left, requirements, dependent)
    }

    fn load_one(&mut self, query: Query, requirement: LoadItem, dependent: &Dependent) -> Query {
        let resource = query.resource;
        match requirement {
            LoadItem::Calculation(calculation, nested) => {
                self.load_calculation(query, *calculation, nested, dependent)
            }
            LoadItem::Aggregate(aggregate) => self.load_aggregate(query, *aggregate, dependent),
            LoadItem::All => {
                let attributes = LoadStatement::from(resource.attribute_names());
                self.load_all(query, attributes, dependent)
            }
            LoadItem::Field { name, args, nested, query: related, as_, page } => {
                match resource.field(name) {
                    Some(Field::Attribute(attribute)) => {
                        let mut query = query.ensure_selected_fields(&[name]);
                        query.private.read.depended_on_fields.push(name);
                        let existing = query.load_through.attribute.get(&name).cloned();
                        let type_ = Some(&attribute.type_);
                        match self.merge_through(
                            existing,
                            nested,
                            type_,
                            &attribute.constraints,
                            dependent,
                        ) {
                            Ok(Some(load)) => {
                                query.load_through.attribute.insert(name, load);
                                query
                            }
                            Ok(None) => query,
                            Err(error) => query.add_error(error),
                        }
                    }
                    Some(Field::Aggregate(_)) => {
                        let item = LoadItem::from((name, nested));
                        if self.is_reusable(dependent, item.clone()) {
                            query
                        } else {
                            query.load(item)
                        }
                    }
                    Some(Field::Calculation(definition)) => {
                        let mut args = args.unwrap_or_default();
                        let as_name = args.remove_name("as").or(as_.map(Value::Atom));
                        let own_name = as_name.is_none();
                        let key = as_name.unwrap_or(Value::Atom(name));
                        match query.resource_calculation(key, &definition, &args) {
                            Ok(mut calculation) => {
                                calculation.load =
                                    (own_name && definition.field).then_some(definition.name);
                                self.load_calculation(query, calculation, nested, dependent)
                            }
                            Err(error) => query.add_error_at(error, &[Value::atom("load")]),
                        }
                    }
                    Some(Field::Relationship(relationship)) => {
                        let further = related_query(
                            relationship.destination(),
                            related,
                            nested,
                            page,
                            dependent.strict,
                        );
                        self.load_relationship(query, &relationship, further, dependent)
                    }
                    None => query.add_error(AshError::framework(format!(
                        "unknown load for {resource:?}: {name:?}"
                    ))),
                }
            }
        }
    }

    // ------------------------------------------------------------------------------ Aggregates

    fn load_aggregate(
        &mut self,
        mut query: Query,
        mut aggregate: Aggregate,
        dependent: &Dependent,
    ) -> Query {
        if self.is_reusable(dependent, LoadItem::from(aggregate.clone())) {
            return query;
        }
        // Whether two aggregates are authorized in the same way is not known yet.
        let comparable = !self.authorize || is_dependency(&aggregate.name);
        let equivalent = query.aggregates.values().find(|other| {
            comparable && other.agg_name == aggregate.agg_name && **other == aggregate
        });
        let target =
            RewriteTarget::Aggregate { name: aggregate.name.clone(), load: aggregate.load };
        let dependency = dependencies::name(&[dependent.usage(target)]);
        if let Some(equivalent) = equivalent {
            if equivalent.load == aggregate.load && equivalent.name == aggregate.name {
                return query;
            }
            let fetch = FetchAgg { name: equivalent.name.clone(), load: equivalent.load };
            let (type_, constraints) = (equivalent.type_.clone(), equivalent.constraints.clone());
            query = add_calculation(query, dependency.clone(), Arc::new(fetch), type_, constraints);
            return add_dependency(query, dependent.source.as_ref(), dependency);
        }
        if query.aggregates.contains_key(&aggregate.name) {
            aggregate.name = dependency;
            aggregate.load = None;
        }
        query.load(aggregate)
    }

    // ---------------------------------------------------------------------------- Calculations

    fn load_calculation(
        &mut self,
        mut query: Query,
        mut calculation: QueryCalculation,
        nested: LoadStatement,
        dependent: &Dependent,
    ) -> Query {
        if self.is_reusable(dependent, LoadItem::from(calculation.clone())) {
            return self.load_through(query, &calculation, nested, dependent);
        }
        let target =
            RewriteTarget::Calculation { name: calculation.name.clone(), load: calculation.load };
        let dependency = dependencies::name(&[dependent.usage(target)]);
        if let Some(equivalent) = self.equivalent_calculation(&query, &calculation).cloned() {
            let is_same =
                equivalent.load == calculation.load && equivalent.name == calculation.name;
            // It may also be this same dependency, already added under its own name.
            if is_same || equivalent.name == dependency {
                let query = self.load_through(query, &equivalent, nested, dependent);
                return add_dependency(query, dependent.source.as_ref(), equivalent.name);
            }
            query = self.load_through(query, &calculation, nested, dependent);
            let fetch = FetchCalc { name: equivalent.name.clone(), load: equivalent.load };
            query = add_calculation(
                query,
                dependency.clone(),
                Arc::new(fetch),
                equivalent.type_.clone(),
                equivalent.constraints.clone(),
            );
            query = add_dependency(query, dependent.source.as_ref(), dependency.clone());
            return add_dependency(query, Some(&dependency), equivalent.name);
        }
        if query.calculations.contains_key(&calculation.name) {
            calculation.name = dependency;
            calculation.load = None;
        }
        let name = calculation.name.clone();
        query = query.load(LoadItem::Calculation(Box::new(calculation), nested));
        let Some(calculation) = query.calculations.get(&name).cloned() else { return query };
        // The rewrites are for the calculation at the top, so the requirements keep its name.
        let query = self.load_requirements(query, &calculation, dependent);
        add_dependency(query, dependent.source.as_ref(), name)
    }

    fn equivalent_calculation<'q>(
        &self,
        query: &'q Query,
        calculation: &QueryCalculation,
    ) -> Option<&'q QueryCalculation> {
        // Whether related data is authorized in the same way is not known yet.
        if self.authorize && calculation.module.has_expression() {
            let expr = expression(&*calculation.module, &calculation.context);
            let context = HydrateContext::new(query.resource);
            let expr = hydrate_refs(&expr, &context).unwrap_or(expr);
            if list_refs(&expr, true, true).iter().any(|r| !r.relationship_path.is_empty()) {
                return None;
            }
        }
        query.calculations.values().find(|other| same_calculation(other, calculation))
    }

    /// Adds what has to be loaded on the value of a calculation.
    fn load_through(
        &mut self,
        mut query: Query,
        calculation: &QueryCalculation,
        nested: LoadStatement,
        dependent: &Dependent,
    ) -> Query {
        let existing = query.load_through.calculation.get(&calculation.name).cloned();
        let type_ = calculation.type_.as_ref();
        match self.merge_through(existing, nested, type_, &calculation.constraints, dependent) {
            Ok(Some(load)) => {
                query.load_through.calculation.insert(calculation.name.clone(), load);
                query
            }
            Ok(None) => query,
            Err(error) => query.add_error(error),
        }
    }
    fn merge_through(
        &self,
        existing: Option<LoadStatement>,
        nested: LoadStatement,
        type_: Option<&TypeRef>,
        constraints: &Keyword,
        dependent: &Dependent,
    ) -> Result<Option<LoadStatement>> {
        match (existing, type_) {
            (None, _) if nested.is_empty() => Ok(None),
            (None, _) => Ok(Some(nested)),
            (Some(existing), Some(type_)) => {
                let context = self.merge_context(dependent);
                types::merge_load(type_, &existing, &nested, constraints, &context).map(Some)
            }
            (Some(existing), None) => Ok(Some(existing.merge(nested))),
        }
    }
    fn merge_context(&self, dependent: &Dependent) -> MergeLoadContext {
        MergeLoadContext {
            domain: self.domain,
            calc_name: dependent.name.clone(),
            calc_load: dependent.load,
            relationship_path: dependent.relationship_path.clone(),
            reuse_values: self.reuse_values,
            strict_loads: dependent.strict,
            authorize: self.authorize,
            authorize_relationships: dependent.authorize_relationships,
        }
    }

    // --------------------------------------------------------------------------- Relationships

    fn load_relationship(
        &mut self,
        mut query: Query,
        relationship: &Arc<Relationship>,
        further: Query,
        dependent: &Dependent,
    ) -> Query {
        let name = relationship.name;
        if !relationship.no_attributes && relationship.manual.is_none() {
            query = query.ensure_selected_fields(&[relationship.source_attribute()]);
        } else if let Some(fields) = relationship.manual.as_ref().and_then(|m| m.select()) {
            query = query.ensure_selected_fields(&fields);
        }
        let existing = query.load.get(&name).and_then(|related| related.as_deref()).cloned();
        let inner = dependent.at(name);
        // How a relationship that is already loaded was authorized can not be known.
        if !dependent.authorize_relationships && self.is_reusable(dependent, LoadItem::from(name)) {
            let related = existing.unwrap_or_else(|| {
                let mut related = Query::new(further.resource).select_only(&[]);
                related.private.read.lazy = true;
                related.private.read.reuse_values = self.reuse_values;
                related
            });
            let related = self.merge(related, &further, &inner);
            query.load.insert(name, Some(Box::new(related)));
            return query;
        }
        match existing {
            Some(existing) if !self.authorize && are_compatible(&existing, &further) => {
                let related = self.merge(existing, &further, &inner);
                query.load.insert(name, Some(Box::new(related)));
                query
            }
            None if !self.authorize => query.load((name, further)),
            _ => self.load_relationship_as_calculation(query, relationship, further, dependent),
        }
    }

    /// Loads a relationship in addition to the one that is loaded in its field.
    ///
    /// Authorized and unauthorized loads of the same relationship can not share results. Whether
    /// authorizing a load changes it can not be told from the query, so a calculation with
    /// `authorize?` always loads its relationships with authorization.
    fn load_relationship_as_calculation(
        &mut self,
        mut query: Query,
        relationship: &Arc<Relationship>,
        further: Query,
        dependent: &Dependent,
    ) -> Query {
        let authorize = dependent.authorize_relationships;
        let usage = dependent.usage(RewriteTarget::Relationship(relationship.name));
        let existing = query.calculations.iter().find_map(|(key, calculation)| {
            let module = calculation.module.as_any()?.downcast_ref::<LoadRelationship>()?;
            let matches = module.relationship == relationship.name
                && module.opts.authorize == Some(authorize)
                && module.query.as_deref().is_some_and(|other| are_compatible(other, &further));
            let usages = dependencies::usages(key).filter(|_| matches)?;
            Some((key.clone(), module.clone(), usages))
        });
        let domain = relationship.domain.map(|d| d.get()).or(self.domain);
        let Some((key, mut module, mut usages)) = existing else {
            let name = dependencies::name(&[usage]);
            let item = kw! { instance_of: relationship.destination() };
            let (type_, constraints) = if relationship.is_many() {
                (TypeRef::array("struct"), kw! { items: item })
            } else {
                (TypeRef::from("struct"), item)
            };
            let mut opts = Opts::new();
            opts.authorize = Some(authorize);
            let module = Arc::new(LoadRelationship {
                relationship: relationship.name,
                query: Some(Box::new(further)),
                domain,
                opts,
            });
            query = add_calculation(query, name.clone(), module, Some(type_), constraints);
            return add_dependency(query, dependent.source.as_ref(), name);
        };
        if usages.contains(&usage) {
            usages.retain(|other| *other != usage);
        }
        usages.insert(0, usage);
        let name = dependencies::name(&usages);
        let current = module.query.take().map_or_else(|| Query::new(further.resource), |q| *q);
        // This has to match how the calculation reads the query, or what is merged has its
        // requirements loaded twice, in two different ways.
        let mut nested = Loader {
            initial_data: None,
            reuse_values: self.reuse_values,
            authorize,
            domain,
            fits_query: HashMap::new(),
        };
        let merged = nested.merge(current, &further, &dependent.at(relationship.name));
        module.query = Some(Box::new(merged));
        query = replace_calculation(query, &key, name.clone(), module);
        add_dependency(query, dependent.source.as_ref(), name)
    }
}

/// The query for a relationship that a calculation needs.
fn related_query(
    destination: Resource,
    query: Option<Box<Query>>,
    nested: LoadStatement,
    page: Option<crate::page::PageOpts>,
    strict: bool,
) -> Query {
    let mut related = match query {
        Some(query) if strict => query.select_fields(&[]),
        Some(query) => *query,
        None if strict => Query::new(destination).select_only(&[]),
        None => Query::new(destination),
    };
    let nested = if strict { make_strict(destination, nested) } else { nested };
    related = related.load_with(nested, strict);
    match page {
        Some(page) => related.page(page),
        None => related,
    }
}
/// Makes the relationships in a statement select nothing but what the statement names.
fn make_strict(resource: Resource, loads: LoadStatement) -> LoadStatement {
    let items = loads.into_iter().map(|item| match item {
        LoadItem::Field { name, args, nested, query, as_, page } => {
            match resource.relationship(name) {
                Some(relationship) => {
                    let query =
                        related_query(relationship.destination(), query, nested, page, true);
                    LoadItem::from((name, query))
                }
                None => LoadItem::Field { name, args, nested, query, as_, page },
            }
        }
        other => other,
    });
    LoadStatement(items.collect())
}
fn are_compatible(left: &Query, right: &Query) -> bool {
    left.resource == right.resource && left.filter == right.filter && left.sort == right.sort
}

fn add_calculation(
    query: Query,
    name: Value,
    module: Arc<dyn crate::resource::calculation::Calculation>,
    type_: Option<TypeRef>,
    constraints: Keyword,
) -> Query {
    match QueryCalculation::new(name, module, type_, constraints) {
        Ok(mut calculation) => {
            calculation.context.base = query.build_context();
            query.load(calculation)
        }
        Err(error) => query.add_error(error),
    }
}
/// Remembers that `source` can only run after `name`.
fn add_dependency(mut query: Query, source: Option<&Value>, name: Value) -> Query {
    if let Some(source) = source
        && *source != name
    {
        let dependencies = &mut query.private.read.calculation_dependencies;
        dependencies.entry(source.clone()).or_default().insert(name);
    }
    query
}
/// Renames a calculation, and gives it another implementation.
fn replace_calculation(
    mut query: Query,
    key: &Value,
    name: Value,
    module: LoadRelationship,
) -> Query {
    let Some(mut calculation) = query.calculations.shift_remove(key) else { return query };
    calculation.name = name.clone();
    calculation.module = Arc::new(module);
    query.calculations.insert(name.clone(), calculation);
    if let Some(load) = query.load_through.calculation.shift_remove(key) {
        query.load_through.calculation.insert(name.clone(), load);
    }
    let renamed = |value: Value| if value == *key { name.clone() } else { value };
    let dependencies = std::mem::take(&mut query.private.read.calculation_dependencies);
    query.private.read.calculation_dependencies = dependencies
        .into_iter()
        .map(|(source, names)| (renamed(source), names.into_iter().map(renamed).collect()))
        .collect();
    query
}

/// The arguments that a calculation is run with on its own.
pub(super) fn default_arguments(definition: &crate::resource::CalculationDef, given: &Map) -> Map {
    let mut arguments = Map::new();
    for argument in &definition.arguments {
        match (given.get_name(argument.name), &argument.default) {
            (Some(value), _) => arguments.put(argument.name, value.clone()),
            (None, Some(default)) => arguments.put(argument.name, default.resolve()),
            (None, None) => &mut arguments,
        };
    }
    arguments
}
