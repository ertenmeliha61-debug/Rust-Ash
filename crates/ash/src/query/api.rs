//! `Ash.Query.*`

use super::*;
use crate::data_layer::{Feature, can};
use crate::error::{ErrorInput, without_input_kind};
use crate::expr::{BoolOp, RefField, template::references_actor};
use crate::filter::{FilterInput, HydrateContext, RefTransformer, hydrate_refs};
use crate::resource::calculation::IntoCalculation;
use crate::resource::{ActionType, AggregateKind};
use crate::sort::{SortField, SortInput, UntrustedSort};
use crate::{ErrorKind, Expr, Keyword, TypeRef, atom};

/// How a filter that is added to a query is resolved.
#[derive(Clone, Default)]
pub struct FilterOptions {
    /// The resources that `parent(..)` refers to, innermost first.
    pub parent_stack: Vec<Resource>,
    /// The values that `upsert_conflict(field)` refers to.
    pub conflicting_upsert_values: Option<Record>,
}

impl Query {
    /// A query for every record of a resource. The base filter and the default context of the
    /// resource are applied.
    pub fn new(resource: impl Into<Resource>) -> Query {
        let resource = resource.into();
        let query = Query::without_base_filter(resource);
        let query = match resource.base_filter() {
            Some(filter) => query.filter(filter.clone()),
            None => query,
        };
        crate::data_layer::transform_query(query)
    }
    /// [`Query::new`] that ignores the base filter of the resource.
    pub fn without_base_filter(resource: impl Into<Resource>) -> Query {
        let resource = resource.into();
        let mut query = Query::empty(resource);
        if !resource.default_context().is_empty() {
            query = query.set_context(resource.default_context().clone());
        }
        // Context for every query that is built in this thread.
        if let Some(Value::Map(context)) = crate::process::get("ash_context") {
            query = query.set_context((*context).clone());
        }
        query
    }
    fn empty(resource: Resource) -> Query {
        Query {
            resource,
            domain: None,
            action: None,
            filter: None,
            sort: vec![],
            sort_input_indices: vec![],
            distinct: None,
            distinct_sort: vec![],
            limit: None,
            offset: 0,
            select: None,
            load: IndexMap::new(),
            load_through: LoadThrough::default(),
            calculations: IndexMap::new(),
            aggregates: IndexMap::new(),
            combination_of: vec![],
            lock: None,
            page: None,
            arguments: IndexMap::new(),
            params: Map::new(),
            context: Map::new(),
            private: Default::default(),
            tenant: None,
            to_tenant: None,
            as_of: None,
            timeout: None,
            errors: vec![],
            valid: true,
            invalid_keys: HashSet::new(),
            action_failed: false,
            phase: QueryPhase::Preparing,
            validated_for_action: None,
            before_action: vec![],
            after_action: vec![],
            before_transaction: vec![],
            after_transaction: vec![],
            around_transaction: vec![],
            authorize_results: vec![],
        }
    }

    // Filtering
    /// Adds a filter. Several filters are combined with `and`.
    pub fn filter(self, filter: impl Into<FilterInput>) -> Self {
        self.filter_with(filter, FilterOptions::default())
    }
    /// [`Query::filter`] for expressions that refer to something outside of the query.
    pub fn filter_with(mut self, filter: impl Into<FilterInput>, options: FilterOptions) -> Self {
        let filter = filter.into();
        match &filter {
            FilterInput::Expr(expr) if expr.is_nil() || expr.is_true() => return self,
            FilterInput::List(items) if items.is_empty() => return self,
            FilterInput::Keyword(keyword) if keyword.is_empty() => return self,
            _ => {}
        }
        if !can(self.resource, Feature::Filter) {
            return self.unsupported("filter", "filtering");
        }
        let context = HydrateContext {
            parent_stack: options.parent_stack,
            conflicting_upsert_values: options.conflicting_upsert_values,
            ..self.hydrate_context()
        };
        let combined = Filter::parse_with(self.resource, filter, &context).and_then(|added| {
            match &self.filter {
                Some(existing) => existing.add(added, BoolOp::And),
                None => Ok(added),
            }
        });
        match combined {
            Ok(filter) => {
                self.filter = Some(filter);
                self
            }
            Err(error) => self.add_error_at(error, &[Value::atom("filter")]),
        }
    }
    /// Adds a filter from untrusted input: only public fields can be used.
    pub fn filter_input(self, filter: impl Into<FilterInput>) -> Self {
        match Filter::parse_input(self.resource, filter) {
            Ok(filter) => self.filter(filter),
            Err(error) => self.add_error_at(error, &[Value::atom("filter")]),
        }
    }
    /// [`Query::filter_input`] with a function that translates the names of fields, such as
    /// `firstName`.
    pub fn filter_input_with(
        self,
        filter: impl Into<FilterInput>,
        ref_transformer: RefTransformer,
    ) -> Self {
        match Filter::parse_input_with(self.resource, filter, ref_transformer) {
            Ok(filter) => self.filter(filter),
            Err(error) => self.add_error_at(error, &[Value::atom("filter")]),
        }
    }
    /// How names in expressions on this query are resolved.
    pub(crate) fn hydrate_context(&self) -> HydrateContext {
        HydrateContext {
            first_combination: self.combination_of.first().cloned().map(Box::new),
            source_context: Some(self.context.clone()),
            ..HydrateContext::new(self.resource)
        }
    }
    fn unsupported(self, option: &str, what: &str) -> Self {
        self.add_error_at(
            format!("Data layer does not support {what}"),
            &[Value::Atom(Atom::new(option))],
        )
    }

    // Sorting
    /// Sorts after the existing sort: by fields of the resource, or by aggregates and calculations
    /// that were added to the query.
    pub fn sort(mut self, sort: impl Into<SortInput>) -> Self {
        let sort = sort.into();
        if sort.0.is_empty() {
            return self;
        }
        match self.resolve_sort(sort, "sort") {
            Ok(sort) => {
                self.sort.extend(sort);
                self.sequence_sorts()
            }
            Err(error) => self.add_error_at(error, &[Value::atom("sort")]),
        }
    }
    /// Sorts before the existing sort.
    pub fn sort_first(mut self, sort: impl Into<SortInput>) -> Self {
        let sort = sort.into();
        if sort.0.is_empty() {
            return self;
        }
        match self.resolve_sort(sort, "sort") {
            Ok(sort) => {
                self.sort_input_indices.iter_mut().for_each(|index| *index += sort.len());
                self.sort.splice(0..0, sort);
                self.sequence_sorts()
            }
            Err(error) => self.add_error_at(error, &[Value::atom("sort")]),
        }
    }
    /// The aggregate or calculation with this name that was added to the query, unless the resource
    /// has a field with the same name.
    fn ad_hoc_field(&self, field: &SortField) -> Option<SortField> {
        let SortField::Name { path, name, args: None } = field else { return None };
        if !path.is_empty() || self.resource.field(*name).is_some() {
            return None;
        }
        let keys = [Value::Atom(*name), Value::str(name.as_str())];
        let aggregate = || keys.iter().find_map(|key| self.aggregates.get(key));
        let calculation = || keys.iter().find_map(|key| self.calculations.get(key));
        aggregate()
            .map(|aggregate| SortField::Aggregate(Arc::new(aggregate.clone())))
            .or_else(|| calculation().map(|c| SortField::Calculation(Arc::new(c.clone()))))
    }
    fn resolve_sort(&self, mut sort: SortInput, option: &str) -> Result<Sort> {
        let (feature, what) = match option {
            "sort" => (Feature::Sort, "sorting"),
            "distinct" => (Feature::Distinct, "distincting"),
            _ => (Feature::DistinctSort, "distinct sorting"),
        };
        if !can(self.resource, feature) {
            return Err(AshError::unknown(format!("Data layer does not support {what}")));
        }
        for item in &mut sort.0 {
            if let Some(field) = self.ad_hoc_field(&item.field) {
                item.field = field;
            }
        }
        crate::sort::parse(self.resource, sort, &self.hydrate_context())
    }
    /// Sorts by untrusted input, such as `-title,views`. Only public fields can be used.
    pub fn sort_input(self, sort: impl Into<UntrustedSort>) -> Self {
        self.add_sort_input(sort.into(), false)
    }
    /// Sorts by untrusted input before the existing sort.
    pub fn sort_input_first(self, sort: impl Into<UntrustedSort>) -> Self {
        self.add_sort_input(sort.into(), true)
    }
    fn add_sort_input(mut self, input: UntrustedSort, first: bool) -> Self {
        if input.0.0.is_empty() {
            return self;
        }
        let sort = crate::sort::parse_input(self.resource, input)
            .and_then(|sort| self.resolve_sort(sort, "sort"));
        let sort = match sort {
            Ok(sort) => sort,
            Err(error) => return self.add_error_at(error, &[Value::atom("sort")]),
        };
        let count = sort.len();
        if first {
            let moved = self.sort_input_indices.iter().map(|index| index + count);
            self.sort_input_indices = (0..count).chain(moved).collect();
            self.sort.splice(0..0, sort);
        } else {
            let start = self.sort.len();
            self.sort_input_indices.extend(start..start + count);
            self.sort.extend(sort);
        }
        self.sequence_sorts()
    }
    /// Sorts unless there already is a sort.
    pub fn default_sort(self, sort: impl Into<SortInput>) -> Self {
        if self.sort.is_empty() { self.sort(sort) } else { self }
    }
    /// Keeps one record for each distinct combination of the fields.
    pub fn distinct(mut self, distinct: impl Into<SortInput>) -> Self {
        match self.resolve_sort(distinct.into(), "distinct") {
            Ok(distinct) => {
                self.distinct.get_or_insert_default().extend(distinct);
                self
            }
            Err(error) => self.add_error_at(error, &[Value::atom("distinct")]),
        }
    }
    /// Which of the records with the same distinct fields to keep.
    pub fn distinct_sort(self, sort: impl Into<SortInput>) -> Self {
        self.add_distinct_sort(sort.into(), false)
    }
    /// [`Query::distinct_sort`] before the existing one.
    pub fn distinct_sort_first(self, sort: impl Into<SortInput>) -> Self {
        self.add_distinct_sort(sort.into(), true)
    }
    fn add_distinct_sort(mut self, sort: SortInput, first: bool) -> Self {
        if sort.0.is_empty() {
            return self;
        }
        match self.resolve_sort(sort, "distinct_sort") {
            Ok(sort) => {
                let at = if first { 0 } else { self.distinct_sort.len() };
                self.distinct_sort.splice(at..at, sort);
                self
            }
            Err(error) => self.add_error_at(error, &[Value::atom("distinct_sort")]),
        }
    }
    /// Gives anonymous calculations in sorts a name that is unique within the sort.
    fn sequence_sorts(mut self) -> Self {
        let all = [Some(&mut self.sort), Some(&mut self.distinct_sort), self.distinct.as_mut()];
        for sort in all.into_iter().flatten() {
            for (index, item) in sort.iter_mut().enumerate() {
                if let RefField::Calculation(calculation) = &mut item.field
                    && calculation.name == Value::Atom(atom!("__calc__"))
                {
                    let calculation = Arc::make_mut(calculation);
                    calculation.name = Value::atom(format!("__calc__{index}"));
                    calculation.load = None;
                }
            }
        }
        self
    }

    /// Adds an ad hoc calculation. The result is in `record.calculations`.
    pub fn calculate(
        self,
        name: impl Into<Value>,
        type_: impl Into<TypeRef>,
        calculation: impl IntoCalculation,
        args: impl Into<Map>,
    ) -> Self {
        self.calculate_with(name, type_, calculation, args, CalculateOpts::default())
    }
    /// [`Query::calculate`] with more options.
    pub fn calculate_with(
        mut self,
        name: impl Into<Value>,
        type_: impl Into<TypeRef>,
        calculation: impl IntoCalculation,
        args: impl Into<Map>,
        opts: CalculateOpts,
    ) -> Self {
        let name = name.into();
        let module = calculation.into_calculation();
        let calculation =
            QueryCalculation::new(name.clone(), module, Some(type_.into()), opts.constraints);
        let mut calculation = match calculation {
            Ok(calculation) => calculation,
            Err(error) => return self.add_error_at(error, &[Value::atom("calculations")]),
        };
        calculation.context.base = opts.context.unwrap_or_else(|| self.build_context());
        calculation.context.resource = Some(self.resource);
        calculation.context.arguments = args.into();
        calculation.filterable = opts.filterable.unwrap_or(calculation.filterable);
        calculation.sortable = opts.sortable.unwrap_or(calculation.sortable);
        calculation.sensitive = opts.sensitive;
        calculation.allow_nil = opts.allow_nil.unwrap_or(calculation.allow_nil);
        calculation.authorize = opts.authorize;
        calculation.async_ = opts.async_;
        let calculation = calculation.with_required_loads(&self, opts.load);
        self.calculations.insert(name, calculation);
        self
    }
    /// Adds an ad hoc aggregate over a path of relationships, or over the unrelated resource in
    /// `opts.resource`. The result is in `record.aggregates`.
    pub fn aggregate(
        self,
        name: impl Into<Value>,
        kind: AggregateKind,
        relationship: &[&str],
        opts: impl Into<AggregateOpts>,
    ) -> Self {
        let mut opts = opts.into();
        let path: Vec<Atom> = relationship.iter().map(|name| Atom::new(name)).collect();
        if !self.supports_aggregate(&kind, opts.resource.is_none()) {
            let error = self.aggregates_not_supported(format!("using {}", kind.as_str()));
            return self.add_error_at(error, &[Value::atom("aggregate")]);
        }
        // A filter in the options applies to what the read action returns.
        if opts.query.is_none() {
            let relationship =
                self.resource.relationship_at(&path).filter(|_| opts.resource.is_none());
            let own_action = relationship.and_then(|relationship| relationship.read_action);
            let related = match opts.resource {
                Some(resource) => Some(resource),
                None => self.resource.related(&path),
            };
            if let Some(related) = related {
                let (action, arguments) = match (opts.read_action, own_action, relationship) {
                    (Some(action), ..) => (Ok(action), Map::new()),
                    (None, Some(action), Some(relationship)) => {
                        (Ok(action), relationship.read_action_arguments.clone())
                    }
                    _ => {
                        let primary = related.require_primary_action(ActionType::Read);
                        (primary.map(|action| action.name), Map::new())
                    }
                };
                let needs_actor = |action: &Atom| {
                    let action = related.action_of_type(*action, ActionType::Read);
                    let filter = action.and_then(|action| action.filter.as_ref());
                    filter.is_some_and(references_actor)
                };
                match action {
                    // The read runs the action, for its actor.
                    Ok(action) if needs_actor(&action) => {}
                    Ok(action) => {
                        let query = Query::new(related).for_read(action, arguments, ());
                        opts.query = Some(Box::new(query));
                    }
                    Err(error) => return self.add_error_at(error, &[Value::atom("aggregate")]),
                }
            }
        }
        match Aggregate::new(self.resource, name, kind, path, opts) {
            Ok(aggregate) => self.with_aggregate(aggregate),
            Err(error) => self.add_error_at(error, &[Value::atom("aggregate")]),
        }
    }

    // Limits
    /// Limits the number of records. `None` keeps the limit as it is; see [`Query::unset`].
    pub fn limit(mut self, limit: impl Into<Option<usize>>) -> Self {
        let Some(limit) = limit.into() else { return self };
        if !can(self.resource, Feature::Limit) {
            return self.unsupported("limit", "limits");
        }
        self.limit = Some(limit);
        self
    }
    /// Skips records. `None` keeps the offset as it is.
    pub fn offset(mut self, offset: impl Into<Option<usize>>) -> Self {
        let Some(offset) = offset.into() else { return self };
        if !can(self.resource, Feature::Offset) {
            return self.unsupported("offset", "offset");
        }
        self.offset = offset;
        self
    }
    /// Which page to read. `false` turns pagination off.
    pub fn page(mut self, page: impl Into<PageOpts>) -> Self {
        let page = page.into();
        match page.validate() {
            Ok(()) => {
                self.page = Some(page);
                self
            }
            Err(_) => {
                let error = AshError::new(ErrorKind::InvalidPage).with("page", page.to_value());
                self.add_error_at(error, &[Value::atom("page")])
            }
        }
    }
    /// Locks the records until the end of the transaction.
    pub fn lock(mut self, lock: impl Into<LockType>) -> Self {
        let lock = lock.into();
        if !can(self.resource, Feature::Lock(&lock)) {
            let lock_type = match lock {
                LockType::ForUpdate => Value::atom("for_update"),
                LockType::Custom(lock) => Value::from(lock),
            };
            let error = AshError::new(ErrorKind::LockNotSupported)
                .resource(self.resource)
                .with("lock_type", lock_type);
            return self.add_error(error);
        }
        self.lock = Some(lock);
        self
    }
    /// Combines several queries over the same resource. The first one must be a
    /// [`Combination::base`]. Everything else in this query applies to the combined result.
    pub fn combination_of(mut self, combinations: Vec<Combination>) -> Self {
        self.combination_of.extend(combinations);
        // References to calculations of the combinations could not be resolved before.
        let Some(Filter { expression: Some(expr), .. }) = &self.filter else { return self };
        match hydrate_refs(expr, &self.hydrate_context()) {
            Ok(expr) => {
                self.filter = Some(Filter { resource: self.resource, expression: Some(expr) });
                self
            }
            Err(error) => self.add_error_at(error, &[Value::atom("filter")]),
        }
    }

    // Arguments
    /// The value of an argument. `None` when it was not given and has no default.
    pub fn fetch_argument(&self, argument: impl Into<Atom>) -> Option<Value> {
        self.arguments.get(&argument.into()).cloned()
    }
    /// The value of an argument, or `nil`.
    pub fn get_argument(&self, argument: impl Into<Atom>) -> Value {
        self.fetch_argument(argument).unwrap_or(Value::Nil)
    }
    /// Sets arguments without casting them.
    pub fn set_arguments(mut self, arguments: impl Into<Map>) -> Self {
        for (name, value) in arguments.into() {
            if let Some(name) = name.as_text() {
                self.arguments.insert(Atom::new(name), value);
            }
        }
        self
    }
    /// Removes an argument, as if it was not given.
    pub fn delete_argument(mut self, argument: impl Into<Atom>) -> Self {
        self.arguments.shift_remove(&argument.into());
        self
    }

    // Settings
    /// Sets the domain of this query and of the queries for the relationships it loads.
    pub fn set_domain(mut self, domain: Domain) -> Self {
        self.domain = Some(domain);
        for query in self.load.values_mut() {
            *query = query.take().map(|query| Box::new(query.set_domain(domain)));
        }
        self
    }
    /// Merges a map into the context. What is under `shared` is passed on to related reads, and is
    /// also available at the top level.
    pub fn set_context(mut self, context: impl Into<Map>) -> Self {
        let as_of =
            crate::context::merge_context(&mut self.context, &mut self.private, context.into());
        if as_of.is_some() {
            self.as_of = as_of;
        }
        self
    }
    /// Sets one key of the context.
    pub fn put_context(self, key: impl Into<Atom>, value: impl Into<Value>) -> Self {
        self.set_context(Map::new().with(key, value))
    }
    /// Sets who reads. Usually the `actor` option of [`Query::for_read`] does that.
    pub fn set_actor(mut self, actor: impl Into<Value>) -> Self {
        self.private.actor = Some(actor.into());
        self
    }
    /// Sets whether to authorize, like the `authorize` option.
    pub fn set_authorize(mut self, authorize: bool) -> Self {
        self.private.authorize = Some(authorize);
        self
    }
    /// Sets who receives the spans of the read, like the `tracer` option.
    pub fn set_tracer(mut self, tracer: Vec<crate::tracer::TracerRef>) -> Self {
        self.private.tracer = tracer;
        self
    }
    /// Only reads data of this tenant.
    pub fn set_tenant(mut self, tenant: impl Into<Value>) -> Self {
        self.tenant = tenant.into().into_option();
        self.to_tenant = self.tenant.as_ref().map(|t| crate::tenant::to_tenant(t, self.resource));
        self
    }
    /// Reads temporal resources as they were at an instant. Applies to related resources too.
    pub fn as_of(self, as_of: impl Into<AsOf>) -> Self {
        let Some(as_of) = as_of.into().into_option() else { return self };
        let shared = Map::new().with("as_of", Value::from(as_of));
        self.set_context(Map::new().with("shared", shared))
    }
    /// Milliseconds after which the read fails. `None` for no timeout. It is ignored when the data
    /// layer neither has transactions with a deadline nor can be used from several threads.
    pub fn timeout(mut self, timeout: Option<u64>) -> Self {
        self.timeout = timeout;
        self
    }
    /// Skips the data layer: the action returns this result (`set_result/2`).
    pub fn set_result(mut self, result: Result<Vec<Record>>) -> Self {
        self.private.read.result = Some(result);
        self
    }
    /// Takes back [`Query::set_result`].
    pub fn clear_result(mut self) -> Self {
        self.private.read.result = None;
        self
    }
    /// Resets parts of the query to what they are in a new one.
    pub fn unset(mut self, parts: &[QueryPart]) -> Self {
        for part in parts {
            match part {
                QueryPart::Action => {
                    self.action = None;
                    self.validated_for_action = None;
                }
                QueryPart::Arguments => self.arguments.clear(),
                QueryPart::Params => self.params = Map::new(),
                QueryPart::Filter => {
                    self.filter = Query::new(self.resource).filter;
                }
                QueryPart::Sort => {
                    self.sort.clear();
                    self.sort_input_indices.clear();
                }
                QueryPart::Distinct => self.distinct = None,
                QueryPart::DistinctSort => self.distinct_sort.clear(),
                QueryPart::Limit => self.limit = None,
                QueryPart::Offset => self.offset = 0,
                QueryPart::Select => self.select = None,
                QueryPart::Load => {
                    self.load.clear();
                    self.load_through = LoadThrough::default();
                    self.calculations.clear();
                    self.aggregates.clear();
                }
                QueryPart::LoadThrough => self.load_through = LoadThrough::default(),
                QueryPart::Calculations => self.calculations.clear(),
                QueryPart::Aggregates => self.aggregates.clear(),
                QueryPart::Combinations => self.combination_of.clear(),
                QueryPart::Lock => self.lock = None,
                QueryPart::Page => self.page = None,
                QueryPart::Context => {
                    self.context = Query::without_base_filter(self.resource).context;
                    *self.private = PrivateContext::default();
                }
                QueryPart::Tenant => {
                    self.tenant = None;
                    self.to_tenant = None;
                }
                QueryPart::AsOf => self.as_of = None,
                QueryPart::Timeout => self.timeout = None,
                QueryPart::Errors => {
                    self.errors.clear();
                    self.invalid_keys.clear();
                    self.valid = true;
                }
                QueryPart::Hooks => {
                    self.before_action.clear();
                    self.after_action.clear();
                    self.before_transaction.clear();
                    self.after_transaction.clear();
                    self.around_transaction.clear();
                    self.authorize_results.clear();
                }
            }
        }
        self
    }

    // Reasoning
    /// Whether everything this query matches also matches `expr`. `None` when that depends on the
    /// data.
    pub fn subset_of(&self, expr: Expr) -> Result<Option<bool>> {
        let (own, other) = self.comparable_filters(expr)?;
        Ok(other.strict_subset(&own))
    }
    /// Whether this query matches everything that matches `expr`. `None` when that depends on the
    /// data.
    pub fn superset_of(&self, expr: Expr) -> Result<Option<bool>> {
        let (own, other) = self.comparable_filters(expr)?;
        Ok(own.strict_subset(&other))
    }
    /// Whether this query matches the same records as `expr`. `None` when that depends on the data.
    pub fn equivalent_to(&self, expr: Expr) -> Result<Option<bool>> {
        let (own, other) = self.comparable_filters(expr)?;
        Ok(match own.strict_subset(&other) {
            Some(true) => other.strict_subset(&own),
            other => other,
        })
    }
    /// Whether this query surely matches a subset of the records that match `expr`.
    pub fn is_subset_of(&self, expr: Expr) -> Result<bool> {
        Ok(self.subset_of(expr)? == Some(true))
    }
    /// Whether the query returns every record that matches the expression.
    pub fn is_superset_of(&self, expr: Expr) -> Result<bool> {
        Ok(self.superset_of(expr)? == Some(true))
    }
    /// Whether the query returns exactly the records that match the expression.
    pub fn is_equivalent_to(&self, expr: Expr) -> Result<bool> {
        Ok(self.equivalent_to(expr)? == Some(true))
    }
    fn comparable_filters(&self, expr: Expr) -> Result<(Filter, Filter)> {
        let context = self.hydrate_context();
        let filter = |expression| Filter { resource: self.resource, expression };
        let own = self.filter.as_ref().and_then(|filter| filter.expression.clone());
        let own = hydrate_refs(&own.unwrap_or_else(|| true.into()), &context)?;
        let other = hydrate_refs(&expr, &context)?;
        // Predicates are merged like in the filter of this query, if it can be used as one.
        let merged = Filter::parse_with(self.resource, other.clone(), &context);
        Ok((filter(Some(own)), merged.unwrap_or(filter(Some(other)))))
    }

    // Errors
    /// Adds an error, which makes the query invalid. A text or a keyword list with `field` and
    /// `message` works as well.
    pub fn add_error(self, error: impl Into<AshError>) -> Self {
        self.add_error_at(error, &[])
    }
    /// Adds an error that happened at a path in the input. The query becomes invalid.
    pub fn add_error_at(mut self, error: impl Into<AshError>, path: &[Value]) -> Self {
        let error = error.into();
        for error in error.leaves() {
            let error = match error.input_kind() {
                Some(ErrorInput::Keyword) => error_from_keyword(error),
                _ => without_input_kind(error.clone()),
            };
            self.errors.insert(0, error.at_path(path));
        }
        self.valid = false;
        self
    }
    /// [`Query::add_error`] for many errors.
    pub fn add_errors(self, errors: impl IntoIterator<Item = AshError>) -> Self {
        errors.into_iter().fold(self, |query, error| query.add_error(error))
    }
    /// The errors as a class error, or `None` when the query is valid.
    pub fn to_error(&self) -> Option<AshError> {
        if self.valid && self.errors.is_empty() {
            return None;
        }
        let mut subject = self.clone();
        let errors = std::mem::take(&mut subject.errors);
        Some(crate::error::to_error_class_for(errors, subject.into()))
    }

    // Hooks
    /// The relationship that the records are read through: its source and its name.
    pub fn accessing_from(&self) -> Option<(Resource, Atom)> {
        self.private.accessing_from
    }

    /// Runs right before the data layer is called.
    pub fn before_action<R: Into<BeforeAction<Query>>>(
        mut self,
        f: impl Fn(Query) -> R + Send + Sync + 'static,
    ) -> Self {
        self.before_action.push(Arc::new(move |q| f(q).into()));
        self
    }
    /// [`Query::before_action`], before the hooks that were added so far.
    pub fn before_action_first<R: Into<BeforeAction<Query>>>(
        mut self,
        f: impl Fn(Query) -> R + Send + Sync + 'static,
    ) -> Self {
        self.before_action.insert(0, Arc::new(move |q| f(q).into()));
        self
    }
    /// Runs on the records, before relationships and calculations are loaded. The hook that was
    /// added last runs first, unless `read_action_after_action_hooks_in_order` is configured.
    pub fn after_action<R: Into<AfterAction<Vec<Record>>>>(
        mut self,
        f: impl Fn(&Query, Vec<Record>) -> Result<R> + Send + Sync + 'static,
    ) -> Self {
        let in_order = crate::config::get().read_action_after_action_hooks_in_order;
        let at = if in_order { self.after_action.len() } else { 0 };
        self.after_action.insert(at, Arc::new(move |q, r| f(q, r).map(Into::into)));
        self
    }
    /// Checks the records for authorization. Runs before the after action hooks.
    pub fn authorize_results(
        mut self,
        f: impl Fn(&Query, Vec<Record>) -> Result<Vec<Record>> + Send + Sync + 'static,
    ) -> Self {
        self.authorize_results.insert(0, Arc::new(f));
        self
    }
    /// Runs before the transaction of the read starts, if it has one.
    pub fn before_transaction(
        mut self,
        f: impl Fn(Query) -> Result<Query> + Send + Sync + 'static,
    ) -> Self {
        self.before_transaction.push(Arc::new(f));
        self
    }
    /// [`Query::before_transaction`], before the hooks that were added so far.
    pub fn before_transaction_first(
        mut self,
        f: impl Fn(Query) -> Result<Query> + Send + Sync + 'static,
    ) -> Self {
        self.before_transaction.insert(0, Arc::new(f));
        self
    }
    /// Runs after the transaction, whether it succeeded or not, and can change the result.
    pub fn after_transaction(
        mut self,
        f: impl Fn(&Query, Result<Vec<Record>>) -> Result<Vec<Record>> + Send + Sync + 'static,
    ) -> Self {
        self.after_transaction.push(Arc::new(f));
        self
    }
    /// [`Query::after_transaction`], before the hooks that were added so far.
    pub fn after_transaction_first(
        mut self,
        f: impl Fn(&Query, Result<Vec<Record>>) -> Result<Vec<Record>> + Send + Sync + 'static,
    ) -> Self {
        self.after_transaction.insert(0, Arc::new(f));
        self
    }
    /// Wraps the transaction. The function gets the query, and a function that goes on with it.
    pub fn around_transaction(
        mut self,
        f: impl Fn(Query, &mut dyn FnMut(Query) -> Result<Results>) -> Result<Results>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.around_transaction.push(Arc::new(f));
        self
    }
    /// [`Query::around_transaction`], before the hooks that were added so far.
    pub fn around_transaction_first(
        mut self,
        f: impl Fn(Query, &mut dyn FnMut(Query) -> Result<Results>) -> Result<Results>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.around_transaction.insert(0, Arc::new(f));
        self
    }
    /// The context for the preparations and validations of this query.
    pub fn build_context(&self) -> crate::Context {
        crate::Context {
            actor: self.private.actor.clone(),
            tenant: self.tenant.clone(),
            as_of: self.as_of.clone(),
            authorize: self.private.authorize,
            tracer: self.private.tracer.clone(),
            domain: self.domain,
            source_context: self.context.clone(),
            bulk: false,
            message: None,
        }
    }
}

/// `InvalidArgument` when there is a field, `InvalidQuery` otherwise.
fn error_from_keyword(error: &AshError) -> AshError {
    let data = error.data();
    let (kind, name) = if data.fields.fetch("field").is_nil() {
        (ErrorKind::InvalidQuery, "fields")
    } else {
        (ErrorKind::InvalidQueryArgument, "field")
    };
    let mut new = AshError::new(kind).vars(&data.vars);
    for name in [name, "message", "value"] {
        if let Some(value) = data.fields.get(name) {
            new = new.with(name, value.clone());
        }
    }
    new.at_path(&data.path)
}

/// Options of [`Query::calculate_with`].
#[derive(Clone, Default)]
pub struct CalculateOpts {
    pub constraints: Keyword,
    /// Who the calculation runs for. Defaults to the actor, tenant and so on of the query.
    pub context: Option<crate::Context>,
    /// Loaded in addition to what the calculation itself requires.
    pub load: LoadStatement,
    pub filterable: Option<crate::resource::Filterable>,
    pub sortable: Option<bool>,
    pub sensitive: bool,
    pub allow_nil: Option<bool>,
    /// Whether related data that the calculation uses is authorized.
    pub authorize: bool,
    pub async_: bool,
}

/// The parts of a query that [`Query::unset`] resets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryPart {
    Action,
    Arguments,
    Params,
    /// Keeps the base filter of the resource.
    Filter,
    Sort,
    Distinct,
    DistinctSort,
    Limit,
    Offset,
    Select,
    /// Everything that is loaded: relationships, calculations and aggregates.
    Load,
    LoadThrough,
    Calculations,
    Aggregates,
    Combinations,
    Lock,
    Page,
    Context,
    Tenant,
    AsOf,
    Timeout,
    Errors,
    Hooks,
}
