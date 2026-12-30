use super::{Query, QueryPart};
use crate::expr::RefField;
use crate::filter::{Filter, HydrateContext};
use crate::resource::info::Field;
use crate::resource::{
    ActionType, AggregateDef, AggregateKind, AggregateTarget, CustomAggregate, DefaultValue,
    Filterable, MultitenancyMode, Relationship, RelationshipType,
};
use crate::sort::SortInput;
use crate::types::StorageStability;
use crate::{
    AshError, Atom, ErrorKind, Expr, Keyword, Map, Resource, Result, TypeRef, Value, atom, map,
};
use indexmap::IndexMap;
use std::sync::Arc;

/// An aggregate in a query: an aggregate of the resource, or an ad hoc one.
#[derive(Clone)]
pub struct Aggregate {
    /// The key of the result. Any value for ad hoc aggregates.
    pub name: Value,
    /// The name of the aggregate of the resource that this was made from.
    pub agg_name: Option<Atom>,
    pub kind: AggregateKind,
    pub relationship_path: Vec<Atom>,
    /// The resource the aggregate starts at.
    pub resource: Resource,
    /// Filters and sorts the related records.
    pub query: Option<Box<Query>>,
    /// An attribute, calculation or aggregate of the related resource.
    pub field: Option<RefField>,
    pub type_: Option<TypeRef>,
    pub constraints: Keyword,
    pub default_value: Value,
    pub implementation: Option<Arc<dyn CustomAggregate>>,
    /// The field of the record that holds the result; `None` to use `record.aggregates`.
    pub load: Option<Atom>,
    pub read_action: Option<Atom>,
    pub read_action_arguments: Map,
    pub join_filters: IndexMap<Vec<Atom>, Expr>,
    pub context: Map,
    pub authorize: bool,
    pub include_nil: bool,
    pub uniq: bool,
    pub filterable: Filterable,
    pub sortable: bool,
    pub sensitive: bool,
    /// `false` when `query` runs on an unrelated resource.
    pub related: bool,
    pub multitenancy: Option<MultitenancyMode>,
}

/// Options for ad hoc aggregates: `AggregateOpts::new().field("likes").default_value(0)`.
#[derive(Clone, Default)]
pub struct AggregateOpts {
    /// The query for the related records. Defaults to one for `read_action`.
    pub query: Option<Box<Query>>,
    /// Added to the filter of the query. Can use `parent(..)`.
    pub filter: Option<Expr>,
    /// Added to the sort of the query.
    pub sort: Option<SortInput>,
    pub field: Option<RefField>,
    /// Aggregates an expression instead of a field. Requires `expr_type`.
    pub expr: Option<Expr>,
    pub expr_type: Option<(TypeRef, Keyword)>,
    /// Arguments for `field`, when it is a calculation.
    pub arguments: Map,
    /// Used when there is no result.
    pub default: Option<Value>,
    pub filterable: Option<bool>,
    pub sortable: Option<bool>,
    /// Overrides the type of the result.
    pub type_: Option<TypeRef>,
    pub constraints: Keyword,
    /// Required for custom aggregates.
    pub implementation: Option<Arc<dyn CustomAggregate>>,
    /// Only consider distinct values. For `count` and `list`.
    pub uniq: bool,
    /// Keep `nil` values. For `list` and `first`.
    pub include_nil: bool,
    /// Filters for the resources on the way to the related one, by their path.
    pub join_filters: Vec<(Vec<Atom>, Expr)>,
    pub sensitive: bool,
    pub authorize: Option<bool>,
    /// Defaults to the read action of the last relationship, and then to the primary read action.
    pub read_action: Option<Atom>,
    pub tenant: Option<Value>,
    /// `Bypass` aggregates the records of all tenants.
    pub multitenancy: Option<MultitenancyMode>,
    /// The aggregate of the resource that this is made from.
    pub agg_name: Option<Atom>,
    /// Aggregates over an unrelated resource, instead of a relationship path.
    pub resource: Option<Resource>,
}

impl AggregateOpts {
    pub fn new() -> Self {
        AggregateOpts::default()
    }
    /// The query for the related records.
    pub fn query(mut self, query: impl Into<Query>) -> Self {
        self.query = Some(Box::new(query.into()));
        self
    }
    /// Only aggregates related records that match. Can use `parent(..)`.
    pub fn filter(mut self, filter: Expr) -> Self {
        self.filter = Some(filter);
        self
    }
    pub fn sort(mut self, sort: impl Into<SortInput>) -> Self {
        self.sort = Some(sort.into());
        self
    }
    pub fn field(mut self, field: impl Into<RefField>) -> Self {
        self.field = Some(field.into());
        self
    }
    /// What to use when there is no result.
    pub fn default_value(mut self, default: impl Into<Value>) -> Self {
        self.default = Some(default.into());
        self
    }
    pub fn uniq(mut self, uniq: bool) -> Self {
        self.uniq = uniq;
        self
    }
    pub fn include_nil(mut self, include_nil: bool) -> Self {
        self.include_nil = include_nil;
        self
    }
    /// Aggregates over this resource instead of a relationship.
    pub fn resource(mut self, resource: impl Into<Resource>) -> Self {
        self.resource = Some(resource.into());
        self
    }
}
/// No options.
impl From<()> for AggregateOpts {
    fn from(_: ()) -> Self {
        AggregateOpts::default()
    }
}

impl Aggregate {
    /// An ad hoc aggregate over the relationship `path` of `resource`, or over
    /// `opts.resource` when that is set (`Ash.Query.Aggregate.new/4`).
    pub fn new(
        resource: Resource,
        name: impl Into<Value>,
        kind: AggregateKind,
        path: Vec<Atom>,
        opts: AggregateOpts,
    ) -> Result<Self> {
        let name = name.into();
        let related = opts.resource.is_none();
        let path = if related { path } else { vec![] };
        let target = match opts.resource {
            Some(resource) => resource,
            None => related_resource(resource, &path)?,
        };

        let mut query = match opts.query {
            Some(query) => *query,
            None => Query::new(target),
        };
        let bypass = opts.multitenancy == Some(MultitenancyMode::Bypass);
        if bypass {
            let private = map! { multitenancy: atom!("bypass_all") };
            query = query.set_context(map! { shared: map! { private: private } });
        }

        let mut join_filters = IndexMap::new();
        for (path, filter) in opts.join_filters {
            if let Some(filter) = parse_join_filter(resource, &path, filter)?.expression {
                join_filters.insert(path, filter);
            }
        }

        let (read_action, read_action_arguments) = match opts.read_action {
            Some(action) => (Some(action), Map::new()),
            None if related => match resource.relationship_at(&path) {
                Some(relationship) => {
                    (relationship.read_action, relationship.read_action_arguments.clone())
                }
                None => (None, Map::new()),
            },
            None => (Some(target.require_primary_action(ActionType::Read)?.name), Map::new()),
        };
        if let Some(action) = read_action
            && query.action.is_none()
        {
            query.action = target.action_of_type(action, ActionType::Read).cloned();
        }

        if matches!(kind, AggregateKind::Custom(_)) && opts.implementation.is_none() {
            return Err(AshError::framework(
                "Must supply implementation when building a `custom` aggregate",
            ));
        }
        let (field, field_type) = match (opts.field, opts.expr) {
            (Some(_), Some(_)) => {
                return Err(AshError::framework(
                    "Cannot supply both `field` and `expr` for an aggregate",
                ));
            }
            (None, Some(expr)) => {
                let Some((type_, constraints)) = opts.expr_type else {
                    return Err(AshError::framework("Must supply `expr_type` when using `expr`"));
                };
                let name = match name.as_text() {
                    Some(name) => format!("{name}_expr"),
                    None => format!("{name:?}_expr"),
                };
                let mut calculation = super::QueryCalculation::from_expr(
                    name,
                    expr,
                    Some(type_.clone()),
                    constraints.clone(),
                )?;
                calculation.sensitive = opts.sensitive;
                calculation.sortable = opts.sortable.unwrap_or(true);
                calculation.filterable = opts.filterable.unwrap_or(true).into();
                (Some(RefField::Calculation(Arc::new(calculation))), Some((type_, constraints)))
            }
            (Some(field), None) => {
                let field = resolve_field(target, field, &opts.arguments)?;
                let type_ = field_type(&field)?;
                (Some(field), type_)
            }
            // Without a field, the primary key is aggregated.
            (None, None) if kind != AggregateKind::Avg => {
                let key = target.primary_key().first().and_then(|name| target.attribute(*name));
                (None, key.map(|key| (key.type_.clone(), key.constraints.clone())))
            }
            (None, None) => (None, None),
        };

        if opts.uniq && !matches!(kind, AggregateKind::Count | AggregateKind::List) {
            return Err(AshError::unknown(format!(
                "{} aggregates do not support the `uniq?` option. Only count and list are \
                 supported currently.",
                kind.as_str()
            )));
        }
        if let Some(field) = &field {
            let implementation = opts.implementation.as_deref();
            validate_storage_stability(&kind, opts.uniq, implementation, field, &field_type)?;
        }
        if related {
            validate_path(resource, &path, read_action)?;
        }
        let (type_, constraints) = match (&kind, opts.type_) {
            (AggregateKind::Custom(type_), None) => (type_.clone(), opts.constraints),
            (_, Some(type_)) => (type_, opts.constraints),
            (kind, None) => kind.result_type(field_type)?,
        };

        if let Some(sort) = opts.sort {
            query = query.sort(sort);
        }
        query = aggregate_query(query);
        if let Some(error) = query.to_error() {
            return Err(error);
        }
        if let Some(filter) = opts.filter {
            let options =
                super::FilterOptions { parent_stack: vec![resource], ..Default::default() };
            query = query.filter_with(filter, options);
        }
        if let Some(tenant) = opts.tenant
            && !bypass
        {
            query = query.set_tenant(tenant);
        }
        if let Some(error) = query.to_error() {
            return Err(error);
        }

        let default = opts.default.unwrap_or(Value::Nil);
        Ok(Aggregate {
            name,
            agg_name: opts.agg_name,
            default_value: if default.is_nil() { kind.default_value() } else { default },
            kind,
            relationship_path: path,
            resource: if related { resource } else { target },
            query: Some(Box::new(query)),
            field,
            type_: Some(type_),
            constraints,
            implementation: opts.implementation,
            load: None,
            read_action,
            read_action_arguments,
            join_filters,
            context: Map::new(),
            authorize: opts.authorize.unwrap_or(true),
            include_nil: opts.include_nil,
            uniq: opts.uniq,
            filterable: opts.filterable.unwrap_or(true).into(),
            sortable: opts.sortable.unwrap_or(true),
            sensitive: opts.sensitive,
            related,
            multitenancy: opts.multitenancy,
        })
    }
    /// The query aggregate for an aggregate of a resource, with its filter and sort resolved.
    pub fn from_resource_aggregate(resource: Resource, aggregate: &AggregateDef) -> Result<Self> {
        let opts = AggregateOpts {
            filter: aggregate.filter.clone(),
            sort: aggregate.sort.clone(),
            field: aggregate.field.map(RefField::Name),
            default: aggregate.default.as_ref().map(DefaultValue::resolve),
            sortable: Some(aggregate.sortable),
            constraints: aggregate.constraints.clone(),
            implementation: aggregate.implementation.clone(),
            uniq: aggregate.uniq,
            include_nil: aggregate.include_nil,
            join_filters: aggregate.join_filters.clone(),
            sensitive: aggregate.sensitive,
            authorize: Some(aggregate.authorize),
            read_action: aggregate.read_action,
            multitenancy: aggregate.multitenancy,
            agg_name: Some(aggregate.name),
            resource: match &aggregate.target {
                AggregateTarget::Relationship(_) => None,
                AggregateTarget::Resource(resource) => Some(resource.get()),
            },
            ..Default::default()
        };
        let path = aggregate.relationship_path().to_vec();
        let built = Aggregate::new(resource, aggregate.name, aggregate.kind.clone(), path, opts)?;
        Ok(Aggregate { filterable: aggregate.filterable, load: Some(aggregate.name), ..built })
    }

    /// The resource whose records are aggregated.
    pub fn related_resource(&self) -> Resource {
        match &self.query {
            Some(query) => query.resource,
            None => self.resource.related(&self.relationship_path).unwrap_or(self.resource),
        }
    }
    /// Whether the result can be `nil`: not for kinds that always have one, nor with a default.
    pub fn allow_nil(&self) -> bool {
        self.kind.allow_nil() && self.default_value.is_nil()
    }
}

impl AggregateKind {
    /// The type and constraints of the result, given those of the aggregated field.
    pub fn result_type(&self, field: Option<(TypeRef, Keyword)>) -> Result<(TypeRef, Keyword)> {
        let field = field.ok_or_else(|| {
            AshError::unknown(format!("Must provide field type for {}", self.as_str()))
        });
        Ok(match self {
            AggregateKind::Custom(type_) => (type_.clone(), Keyword::new()),
            AggregateKind::Count => ("integer".into(), Keyword::new()),
            AggregateKind::Exists => ("boolean".into(), Keyword::new()),
            AggregateKind::Avg => {
                field?;
                ("float".into(), Keyword::new())
            }
            AggregateKind::List => {
                let (type_, constraints) = field?;
                (TypeRef::array(type_), Keyword::new().with("items", constraints))
            }
            AggregateKind::First | AggregateKind::Sum | AggregateKind::Max | AggregateKind::Min => {
                field?
            }
        })
    }
    /// The result when there are no records.
    pub fn default_value(&self) -> Value {
        match self {
            AggregateKind::Count => Value::Int(0),
            AggregateKind::List => Value::list(Vec::<Value>::new()),
            _ => Value::Nil,
        }
    }
    /// Whether the result can be `nil` when there is no default.
    pub fn allow_nil(&self) -> bool {
        !matches!(self, AggregateKind::Count | AggregateKind::Exists | AggregateKind::List)
    }
    /// How stable the stored form of a field has to be to use it in this kind of aggregate.
    pub fn min_storage_stability(
        &self,
        uniq: bool,
        implementation: Option<&dyn CustomAggregate>,
    ) -> StorageStability {
        match self {
            AggregateKind::Custom(_) => implementation
                .map_or(StorageStability::Stable, |module| module.min_storage_stability()),
            AggregateKind::Count
            | AggregateKind::First
            | AggregateKind::List
            | AggregateKind::Exists
                if !uniq =>
            {
                StorageStability::Opaque
            }
            _ => StorageStability::Stable,
        }
    }
}

fn no_such_relationship(resource: Resource, name: Atom) -> AshError {
    AshError::new(ErrorKind::NoSuchQueryRelationship).resource(resource).with("relationship", name)
}
fn related_resource(resource: Resource, path: &[Atom]) -> Result<Resource> {
    path.iter().try_fold(resource, |resource, name| {
        let relationship =
            resource.relationship(*name).ok_or_else(|| no_such_relationship(resource, *name))?;
        Ok(relationship.destination())
    })
}
fn parse_join_filter(resource: Resource, path: &[Atom], filter: Expr) -> Result<Filter> {
    // The resources that `parent(..)` refers to: every one on the way, innermost first.
    let mut parents = vec![resource];
    for name in path {
        let source = parents[0];
        let relationship = source.relationship(*name).ok_or_else(|| {
            AshError::framework(format!("No such relationship: {source:?}.{name} in join_filter"))
        })?;
        parents.insert(0, relationship.destination());
    }
    let destination = parents.remove(0);
    let context = HydrateContext::new(destination).with_parent_stack(parents);
    Filter::parse_with(destination, filter, &context)
}

pub(crate) fn no_such_aggregate_field(resource: Resource, name: Atom) -> AshError {
    AshError::framework(format!("No such field for {resource:?}: {name:?}"))
}
/// Finds a field that was given by name. Calculations get their arguments.
fn resolve_field(resource: Resource, field: RefField, arguments: &Map) -> Result<RefField> {
    let RefField::Name(name) = field else { return Ok(field) };
    Ok(match resource.field(name) {
        Some(Field::Attribute(attribute)) => RefField::Attribute(attribute),
        Some(Field::Calculation(definition)) => {
            let mut calculation = super::QueryCalculation::from_resource_calculation(
                resource,
                &definition,
                arguments,
                None,
                true,
            )?;
            calculation.load = Some(name);
            RefField::Calculation(Arc::new(calculation))
        }
        Some(Field::Aggregate(aggregate)) => {
            RefField::Aggregate(Arc::new(Aggregate::from_resource_aggregate(resource, &aggregate)?))
        }
        Some(Field::Relationship(_)) | None => {
            return Err(no_such_aggregate_field(resource, name));
        }
    })
}
fn field_type(field: &RefField) -> Result<Option<(TypeRef, Keyword)>> {
    Ok(match field {
        RefField::Name(_) => None,
        RefField::Attribute(field) => Some((field.type_.clone(), field.constraints.clone())),
        RefField::Calculation(field) => {
            field.type_.clone().map(|type_| (type_, field.constraints.clone()))
        }
        RefField::Aggregate(field) => {
            field.type_.clone().map(|type_| (type_, field.constraints.clone()))
        }
    })
}

fn validate_storage_stability(
    kind: &AggregateKind,
    uniq: bool,
    implementation: Option<&dyn CustomAggregate>,
    field: &RefField,
    type_: &Option<(TypeRef, Keyword)>,
) -> Result<()> {
    let rank = |stability| match stability {
        StorageStability::Stable => 0,
        StorageStability::Runtime => 1,
        StorageStability::Opaque => 2,
    };
    let stability = match type_ {
        Some((type_, constraints)) => crate::types::storage_stability(type_, constraints),
        None => StorageStability::Stable,
    };
    if rank(stability) <= rank(kind.min_storage_stability(uniq, implementation)) {
        return Ok(());
    }
    let name = field.name();
    Err(AshError::new(ErrorKind::InvalidQuery).field(name).message(format!(
        ":{} aggregates{} cannot use {name:?}, because its storage is not stable",
        kind.as_str(),
        if uniq { " with `uniq?`" } else { "" },
    )))
}

/// Checks that every resource on the way can be read.
fn validate_path(resource: Resource, path: &[Atom], read_action: Option<Atom>) -> Result<()> {
    let Some((name, rest)) = path.split_first() else { return Ok(()) };
    let relationship =
        resource.relationship(*name).ok_or_else(|| no_such_relationship(resource, *name))?;
    let destination = relationship.destination();
    let no_read_action = |resource: Resource| {
        AshError::new(ErrorKind::NoReadAction).resource(resource).with("when", "aggregating")
    };
    if relationship.type_ == RelationshipType::ManyToMany {
        let through = relationship.through();
        if through.primary_action(ActionType::Read).is_none() {
            return Err(no_read_action(through));
        }
    }
    // The last relationship is read with the action of the aggregate, the others with their own.
    let has_read_action = |relationship: &Relationship| {
        (rest.is_empty() && read_action.is_some())
            || relationship.read_action.is_some()
            || destination.primary_action(ActionType::Read).is_some()
    };
    if !has_read_action(relationship) {
        return Err(no_read_action(destination));
    }
    validate_path(destination, rest, read_action)
}

/// Aggregates run over everything that matches, so limits are refused and loads are dropped.
fn aggregate_query(query: Query) -> Query {
    if query.limit.is_some() {
        query.add_error("Cannot set limit on aggregate query")
    } else if query.offset != 0 {
        query.add_error("Cannot set offset on aggregate query")
    } else {
        query.unset(&[QueryPart::Load])
    }
}

impl PartialEq for Aggregate {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.kind == other.kind
            && self.relationship_path == other.relationship_path
            && self.field.as_ref().map(RefField::name) == other.field.as_ref().map(RefField::name)
            && self.query.as_ref().map(|q| &q.filter) == other.query.as_ref().map(|q| &q.filter)
    }
}
impl std::fmt::Debug for Aggregate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut path: Vec<String> =
            self.relationship_path.iter().map(|name| name.to_string()).collect();
        write!(f, "#{}<", self.kind.as_str())?;
        let Some(query) = &self.query else { return write!(f, "{}>", path.join(".")) };
        match &self.field {
            Some(RefField::Aggregate(field)) if field.agg_name.is_none() => {
                path.push(format!("{field:?}"));
            }
            Some(RefField::Calculation(field)) if field.calc_name.is_none() => {
                path.push(format!("{field:?}"));
            }
            Some(field) => path.push(field.name().to_string()),
            None => {}
        }
        write!(f, "{} from {query:?}>", path.join("."))
    }
}
