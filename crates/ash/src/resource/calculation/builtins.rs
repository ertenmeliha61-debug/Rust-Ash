//! Built in calculations.

use super::*;
use crate::expr::{EvalOpts, RefField, eval_records, function::Evaluated};
use crate::filter::{HydrateContext, hydrate_refs, unstable::references_unstable_storage};
use crate::load::LoadItem;
use crate::temporal::AsOf;
use crate::{AshError, Domain, ErrorKind, Opts};
use std::any::Any;

/// Concatenates fields: `calculate :full_name, :string, concat([:first_name, :last_name], " ")`.
pub fn concat(keys: Vec<Atom>, separator: impl Into<String>) -> Arc<dyn Calculation> {
    Arc::new(Concat { keys, separator: separator.into() })
}

/// See [`concat()`].
#[derive(Clone, Debug)]
pub struct Concat {
    pub keys: Vec<Atom>,
    pub separator: String,
}
impl Calculation for Concat {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Calculation.Concat")
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("keys", self.keys.clone()).with("separator", &self.separator)
    }
    fn init(&self) -> Result<()> {
        if self.keys.is_empty() {
            return Err("Expected a `keys` option for which keys to concat".into());
        }
        Ok(())
    }
    fn calculate(
        &self,
        records: &[Record],
        _context: &CalculationContext,
    ) -> Result<Option<Vec<Value>>> {
        let concat = |record: &Record| {
            let parts: Vec<String> =
                self.keys.iter().map(|key| record.value(*key).to_string()).collect();
            Value::from(parts.join(&self.separator))
        };
        Ok(Some(records.iter().map(concat).collect()))
    }
    fn expression(&self, _context: &CalculationContext) -> Expr {
        let mut keys = self.keys.iter();
        let first = keys.next().map_or(Expr::Value(Value::Nil), Expr::field);
        keys.fold(first, |expr, key| {
            let expr = Expr::op("<>", expr, self.separator.as_str());
            Expr::op("<>", expr, Expr::field(key))
        })
    }
    fn has_expression(&self) -> bool {
        true
    }
    fn load(&self, _query: &Query, _context: &CalculationContext) -> LoadStatement {
        LoadStatement::from(self.keys.clone())
    }
}

/// The value of an expression.
#[derive(Clone, Debug)]
pub struct Expression {
    pub expr: Expr,
}
impl Expression {
    fn filled(&self, context: &CalculationContext) -> Result<Expr> {
        fill_template(&self.expr, &template_opts(context))
    }
}
impl Calculation for Expression {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Calculation.Expression")
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("expr", Value::Expr(Arc::new(self.expr.clone())))
    }
    fn calculate(
        &self,
        records: &[Record],
        context: &CalculationContext,
    ) -> Result<Option<Vec<Value>>> {
        evaluate(&self.expr, records, context).map(Some)
    }
    fn expression(&self, context: &CalculationContext) -> Expr {
        let expr = self.filled(context).unwrap_or_else(|_| self.expr.clone());
        match &context.type_ {
            Some(type_) if !has_type(&expr, type_) => {
                type_expr(expr, type_, &context.constraints, false)
            }
            _ => expr,
        }
    }
    fn has_expression(&self) -> bool {
        true
    }
    fn load(&self, query: &Query, context: &CalculationContext) -> LoadStatement {
        let hydrate = HydrateContext {
            eval: true,
            source_context: Some(query.context.clone()),
            calculation_context: Some(context.base.clone()),
            ..HydrateContext::new(query.resource)
        };
        let Ok(expr) = self.filled(context).and_then(|expr| hydrate_refs(&expr, &hydrate)) else {
            return LoadStatement::default();
        };
        let mut loads = LoadStatement::default();
        for reference in crate::filter::list_refs(&expr, false, false) {
            let leaf = match reference.field {
                RefField::Name(name) => LoadItem::from(name),
                RefField::Attribute(attribute) => LoadItem::from(attribute.name),
                RefField::Calculation(calculation) => {
                    LoadItem::from(Arc::unwrap_or_clone(calculation))
                }
                RefField::Aggregate(aggregate) => LoadItem::from(Arc::unwrap_or_clone(aggregate)),
            };
            let leaf = LoadStatement(vec![leaf]);
            loads = loads.merge(LoadStatement::at_path(&reference.relationship_path, leaf));
        }
        for aggregate in crate::filter::used_aggregates(&expr, &[]) {
            loads = loads.merge(LoadStatement::from(aggregate));
        }
        loads
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}

/// Whether the expression already is a `type(..)` call with the given type.
fn has_type(expr: &Expr, type_: &TypeRef) -> bool {
    let (name, args) = match expr {
        Expr::Function(function) => (function.func.name(), &function.args),
        Expr::Call(call) if call.relationship_path.is_empty() => (call.name, &call.args),
        _ => return false,
    };
    name == atom!("type")
        && args.get(1).and_then(Expr::as_value).and_then(Value::as_type) == Some(type_)
}
fn template_opts(context: &CalculationContext) -> TemplateOpts<'_> {
    TemplateOpts {
        actor: Some(context.base.actor.as_ref().unwrap_or(&Value::Nil)),
        tenant: Some(context.base.tenant.as_ref().unwrap_or(&Value::Nil)),
        args: Some(&context.arguments),
        context: Some(&context.base.source_context),
        ..Default::default()
    }
}
fn evaluate(expr: &Expr, records: &[Record], context: &CalculationContext) -> Result<Vec<Value>> {
    let Some(first) = records.first() else { return Ok(vec![]) };
    let resource = first.resource;
    let hydrate = HydrateContext {
        eval: true,
        source_context: Some(context.source_context.clone()),
        ..HydrateContext::new(resource)
    };
    let expr = hydrate_refs(&fill_template(expr, &template_opts(context))?, &hydrate)?;
    // `now()` and the other relative time functions are only known once the names are resolved.
    let as_of = match &context.as_of {
        Some(AsOf::Instant(instant)) => Some(*instant),
        _ => None,
    };
    let expr = fill_template(&expr, &TemplateOpts { as_of, ..template_opts(context) })?;
    // Without a domain, nothing is loaded: what the expression needs was loaded, and authorized,
    // because of [`Calculation::load`].
    let opts = EvalOpts {
        resource: Some(resource),
        actor: context.actor.clone(),
        tenant: context.tenant.clone(),
        unknown_on_unknown_refs: true,
        ..Default::default()
    };
    let value = |value| match value {
        Evaluated::Known(value) => Ok(cast_stored_if_possible(value, context)),
        // The data layer can not evaluate these expressions either, so `nil` would hide that there
        // is no way to calculate them.
        Evaluated::Unknown if references_unstable_storage(&expr) => {
            Err(AshError::new(ErrorKind::InvalidExpression)
                .with("expression", Value::expr(expr.clone()))
                .message(
                    "cannot be calculated in Elixir, and cannot be calculated in the data \
                     layer, because it references values with unstable storage",
                ))
        }
        Evaluated::Unknown => Ok(Value::Nil),
    };
    eval_records(&expr, records, &opts)?.into_iter().map(value).collect()
}
fn cast_stored_if_possible(value: Value, context: &CalculationContext) -> Value {
    match &context.type_ {
        Some(type_) => {
            crate::types::cast_stored(type_, value.clone(), &context.constraints).unwrap_or(value)
        }
        None => value,
    }
}

/// An expression that is always evaluated in memory.
#[derive(Clone, Debug)]
pub struct RuntimeExpression {
    pub expr: Expr,
}
impl Calculation for RuntimeExpression {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Calculation.RuntimeExpression")
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("expr", Value::Expr(Arc::new(self.expr.clone())))
    }
    fn calculate(
        &self,
        records: &[Record],
        context: &CalculationContext,
    ) -> Result<Option<Vec<Value>>> {
        evaluate(&self.expr, records, context).map(Some)
    }
}

/// The same value for every record.
#[derive(Clone, Debug)]
pub struct Literal {
    pub value: Value,
    /// `value` is a list that already has one value for every record.
    pub precomputed: bool,
}
impl Calculation for Literal {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Calculation.Literal")
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("value", &self.value).with("precomputed?", self.precomputed)
    }
    fn calculate(
        &self,
        records: &[Record],
        _context: &CalculationContext,
    ) -> Result<Option<Vec<Value>>> {
        Ok(Some(if self.precomputed {
            self.value.clone().wrap_list()
        } else {
            vec![self.value.clone(); records.len()]
        }))
    }
}

/// A calculation that was already loaded, under another name.
#[derive(Clone, Debug)]
pub struct FetchCalc {
    /// The key in `record.calculations`, unless `load` is set.
    pub name: Value,
    /// The field that holds the value.
    pub load: Option<Atom>,
}
impl Calculation for FetchCalc {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Calculation.FetchCalc")
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("load", self.load).with("name", &self.name)
    }
    fn calculate(
        &self,
        records: &[Record],
        _context: &CalculationContext,
    ) -> Result<Option<Vec<Value>>> {
        Ok(Some(fetch(records, self.load, |r| r.calculations.get(&self.name))))
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}
/// An aggregate that was already loaded, under another name.
#[derive(Clone, Debug)]
pub struct FetchAgg {
    /// The key in `record.aggregates`, unless `load` is set.
    pub name: Value,
    /// The field that holds the value.
    pub load: Option<Atom>,
}
impl Calculation for FetchAgg {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Calculation.FetchAgg")
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("load", self.load).with("name", &self.name)
    }
    fn calculate(
        &self,
        records: &[Record],
        _context: &CalculationContext,
    ) -> Result<Option<Vec<Value>>> {
        Ok(Some(fetch(records, self.load, |r| r.aggregates.get(&self.name))))
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}
fn fetch(
    records: &[Record],
    field: Option<Atom>,
    other: impl Fn(&Record) -> Option<&Value>,
) -> Vec<Value> {
    let value = |record: &Record| match field {
        Some(field) => record.value(field),
        None => other(record).cloned().unwrap_or(Value::Nil),
    };
    records.iter().map(value).collect()
}

/// Loads an attribute as a calculation. Can be used to load the same attribute with different load
/// statements applied.
#[derive(Clone, Debug)]
pub struct LoadAttribute {
    pub attribute: Atom,
    pub load: Option<LoadStatement>,
    pub domain: Option<Domain>,
    pub opts: Opts,
}
impl Calculation for LoadAttribute {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Calculation.LoadAttribute")
    }
    fn opts(&self) -> Keyword {
        Keyword::new()
            .with("attribute", self.attribute)
            .with("load", self.load.as_ref().map(|load| format!("{load:?}")))
            .with("domain", self.domain)
    }
    fn load(&self, _query: &Query, _context: &CalculationContext) -> LoadStatement {
        LoadStatement::from(self.attribute)
    }
    fn calculate(
        &self,
        records: &[Record],
        context: &CalculationContext,
    ) -> Result<Option<Vec<Value>>> {
        let load = match &self.load {
            Some(load) => LoadItem::from((self.attribute, load.clone())),
            None => LoadItem::from(self.attribute),
        };
        load_field(records, self.attribute, load, nested_opts(&self.opts, self.domain, context))
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}

/// Loads a relationship as a calculation. Can be used to load the same relationship with a
/// different query.
#[derive(Clone, Debug)]
pub struct LoadRelationship {
    pub relationship: Atom,
    pub query: Option<Box<Query>>,
    /// Required, unless the resource has a domain.
    pub domain: Option<Domain>,
    pub opts: Opts,
}
impl Calculation for LoadRelationship {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Calculation.LoadRelationship")
    }
    fn opts(&self) -> Keyword {
        Keyword::new()
            .with("relationship", self.relationship)
            .with("query", self.query.as_ref().map(|query| format!("{query:?}")))
            .with("domain", self.domain)
    }
    fn load(&self, query: &Query, _context: &CalculationContext) -> LoadStatement {
        match query.resource.relationship(self.relationship) {
            Some(relationship) => LoadStatement::from(relationship.source_attribute()),
            None => LoadStatement::default(),
        }
    }
    fn calculate(
        &self,
        records: &[Record],
        context: &CalculationContext,
    ) -> Result<Option<Vec<Value>>> {
        let Some(first) = records.first() else { return Ok(Some(vec![])) };
        let relationship = first.resource.relationship(self.relationship).ok_or_else(|| {
            AshError::new(ErrorKind::NoSuchRelationshipLoad)
                .resource(first.resource)
                .with("relationship", self.relationship)
        })?;
        let query = match &self.query {
            Some(query) => (**query).clone(),
            None => Query::new(relationship.destination()),
        };
        let load = LoadItem::from((self.relationship, query));
        load_field(records, self.relationship, load, nested_opts(&self.opts, self.domain, context))
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}

/// The options for a nested call: the given ones, and those of the context for the rest.
fn nested_opts(given: &Opts, domain: Option<Domain>, context: &CalculationContext) -> Opts {
    let defaults = context.to_opts();
    let mut opts = given.clone();
    opts.domain = domain.or(opts.domain);
    opts.actor = opts.actor.or(defaults.actor);
    opts.tenant = opts.tenant.or(defaults.tenant);
    opts.as_of = opts.as_of.or(defaults.as_of);
    opts.authorize = opts.authorize.or(defaults.authorize);
    if opts.tracer.is_empty() {
        opts.tracer = defaults.tracer;
    }
    opts.context = match (defaults.context, opts.context) {
        (Some(shared), Some(own)) => Some(shared.deep_merge(own)),
        (shared, own) => own.or(shared),
    };
    opts
}
fn load_field(
    records: &[Record],
    field: Atom,
    load: LoadItem,
    opts: Opts,
) -> Result<Option<Vec<Value>>> {
    let loaded = crate::load(records.to_vec(), load, opts)?;
    Ok(Some(loaded.iter().map(|record| record.value(field)).collect()))
}
