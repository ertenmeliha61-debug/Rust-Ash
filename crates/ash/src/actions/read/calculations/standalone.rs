//! Evaluating a calculation on its own.

use super::requirements::default_arguments;
use super::run::with_trace;
use crate::actions::helpers::set_context_and_get_opts;
use crate::actions::read::scope::CalcScope;
use crate::data_layer::{self, Feature};
use crate::expr::{EvalOpts, RefField, eval, function::Evaluated};
use crate::filter::unstable::unstable_storage_refs;
use crate::load::{LoadItem, LoadStatement};
use crate::resource::{Argument, CalculationDef, Resource};
use crate::temporal::AsOf;
use crate::{
    AshError, Atom, CalculationContext, Context, ErrorKind, Expr, Map, Opts, Query, Record, Result,
    Value, atom,
};
use std::sync::Arc;

/// Evaluates a calculation on its own (`Ash.calculate/3`): on the `record` of the options, or on one
/// that is made up from the `refs`.
pub fn calculate(resource: Resource, calculation: Atom, mut opts: Opts) -> Result<Value> {
    opts.authorize = opts.authorize.or(Some(true));
    let given = opts.record.take();
    let resource = given.as_ref().map_or(resource, |record| record.resource);
    // Without a record, there is nothing but the given values.
    let reuse_values = given.is_none() || opts.reuse_values == Some(true);
    let domain = opts.domain.or_else(|| resource.domain());
    let (query, opts) = set_context_and_get_opts(domain, Query::new(resource), opts)?;
    let definition = resource
        .calculation(calculation)
        .ok_or_else(|| AshError::unknown("No such calculation"))?;
    let mut record = given.map_or_else(|| Record::new(resource), |record| *record);
    for (name, value) in opts.refs.clone().unwrap_or_default() {
        if let Some(name) = name.as_text().map(Atom::new) {
            record.fields.insert(name, value);
        }
    }
    let as_of = opts.as_of.as_ref().map(|as_of| as_of.read_instant()).transpose()?;
    let mut source_context = opts.context.clone().unwrap_or_default();
    if let Some(as_of) = as_of {
        let shared = Map::new().with(atom!("as_of"), as_of);
        let context = Map::new().with(atom!("as_of"), as_of).with(atom!("shared"), shared);
        source_context = source_context.deep_merge(context);
    }
    let context = CalculationContext {
        base: Context {
            actor: opts.actor.clone(),
            tenant: opts.tenant.clone(),
            as_of: as_of.map(AsOf::Instant),
            authorize: opts.authorize,
            tracer: opts.tracer.clone(),
            domain: query.domain,
            source_context,
            ..Default::default()
        },
        resource: Some(resource),
        type_: Some(definition.type_.clone()),
        constraints: definition.constraints.clone(),
        arguments: default_arguments(definition, &opts.args.clone().unwrap_or_default()),
    };
    let standalone =
        Standalone { resource, definition, record, context, as_of, reuse_values, opts, query };
    standalone.run()
}

struct Standalone<'a> {
    resource: Resource,
    definition: &'a Arc<CalculationDef>,
    record: Record,
    context: CalculationContext,
    as_of: Option<chrono::DateTime<chrono::Utc>>,
    reuse_values: bool,
    opts: Opts,
    query: Query,
}
impl Standalone<'_> {
    fn has_primary_key(&self) -> bool {
        let keys = self.resource.primary_key();
        let is_set = |key: &Atom| {
            self.record.get(*key).is_some_and(|value| !value.is_nil() && !value.is_not_loaded())
        };
        !keys.is_empty() && keys.iter().all(is_set)
    }
    fn run(self) -> Result<Value> {
        let module = &self.definition.calculation;
        if !self.reuse_values || !module.has_expression() {
            if self.has_primary_key() {
                return self.load();
            }
            if !module.has_calculate() {
                return Err(AshError::unknown(format!(
                    "Module {} does not have an expression or calculate function",
                    module.name()
                )));
            }
            return match self.calculate()? {
                Some(value) => Ok(value),
                None => Err(AshError::unknown("Invalid calculation return")),
            };
        }

        let scope = CalcScope {
            actor: self.context.actor.clone(),
            tenant: self.context.tenant.clone(),
            source_context: self.context.source_context.clone(),
            as_of: self.as_of,
            domain: self.query.domain,
            ..Default::default()
        };
        let expr = scope.hydrate(&module.expression(&self.context), self.resource)?;
        // The relative time functions are only known once the names are resolved. The data layer
        // is given the expression as it is, so they are replaced here.
        let expr = scope.fill(&expr, &self.context.arguments)?;
        if self.has_primary_key() {
            return self.load();
        }
        if requires_primary_key(&expr) {
            return Err(AshError::new(ErrorKind::CalculationRequiresPrimaryKey)
                .resource(self.resource)
                .with("calculation", self.definition.name));
        }
        let unstable = unstable_storage_refs(&expr);
        let expr = replace_refs(&expr, &self.record);
        if self.opts.use_data_layer != Some(true)
            && let Some(value) = self.evaluate(&expr)
        {
            return Ok(value);
        }
        // The references were replaced by the values of the record. For attributes with unstable
        // storage these are decrypted values or ciphertexts, which the data layer must not see.
        if let Some(reference) = unstable.first() {
            return Err(AshError::new(ErrorKind::InvalidExpression)
                .with("expression", self.definition.name)
                .message(format!(
                    "cannot be calculated in Elixir, and the data layer cannot receive the value \
                     of {:?}, because its storage is unstable",
                    reference.name()
                )));
        }
        if !data_layer::can(self.resource, Feature::Calculate) {
            return Err(AshError::unknown(format!(
                "Failed to run calculation in memory, or in the data layer, and no `calculate/3` \
                 is defined on {}. Data layer does not support one-off calculations.",
                module.name()
            )));
        }
        let context = Map::new()
            .with(atom!("actor"), self.context.actor.clone())
            .with(atom!("tenant"), self.context.tenant.clone())
            .with(atom!("arguments"), self.context.arguments.clone());
        let error = match data_layer::calculate(self.resource, &[expr], &context) {
            Ok(values) => return Ok(values.into_iter().next().unwrap_or(Value::Nil)),
            Err(error) => error,
        };
        let is_expression = module.name() == "Ash.Resource.Calculation.Expression";
        if !module.has_calculate() || is_expression {
            return Err(AshError::unknown(format!(
                "Failed to run calculation in memory, or in the data layer, and no `calculate/3` \
                 is defined on {}. Data layer returned {error}",
                module.name()
            )));
        }
        self.calculate()?.ok_or_else(|| {
            AshError::unknown(format!(
                "Failed to run calculation in memory, or in the data layer. Data layer returned \
                 {error}"
            ))
        })
    }
    /// The value for the expression in memory, or `None` when it needs the data layer.
    fn evaluate(&self, expr: &Expr) -> Option<Value> {
        let opts = EvalOpts {
            record: Some(self.record.clone()),
            resource: Some(self.resource),
            actor: self.context.actor.clone(),
            tenant: self.context.tenant.clone(),
            context: self.context.source_context.clone(),
            unknown_on_unknown_refs: true,
            ..Default::default()
        };
        let name = Value::Atom(self.definition.name);
        with_trace(self.resource, &name, &self.context, || match eval(expr, &opts) {
            Ok(Evaluated::Known(value)) => Some(value),
            _ => None,
        })
    }
    /// Runs the calculation on the record.
    fn calculate(&self) -> Result<Option<Value>> {
        let name = Value::Atom(self.definition.name);
        let records = std::slice::from_ref(&self.record);
        let values = with_trace(self.resource, &name, &self.context, || {
            self.definition.calculation.calculate(records, &self.context)
        })?;
        Ok(values.and_then(|values| values.into_iter().next()))
    }
    /// Loads the calculation on the record.
    fn load(self) -> Result<Value> {
        let name = self.definition.name;
        let mut opts = Opts::new();
        opts.domain = self.query.domain;
        opts.actor = self.opts.actor.clone();
        opts.tenant = self.opts.tenant.clone();
        opts.authorize = self.opts.authorize;
        opts.tracer = self.opts.tracer.clone();
        opts.reuse_values = Some(self.reuse_values);
        opts.as_of = self.as_of.map(AsOf::Instant);
        opts.context = self.opts.context.clone();
        // Without the defaults, which would be checked like input.
        let given = self.opts.args.unwrap_or_default();
        let given =
            |argument: &Argument| Some((argument.name, given.get_name(argument.name)?.clone()));
        let arguments: Map = self.definition.arguments.iter().filter_map(given).collect();
        let load = LoadStatement(vec![LoadItem::from((name, arguments))]);
        let record = crate::load(self.record, load, opts)?;
        Ok(if self.definition.field {
            record.value(name)
        } else {
            record.calculations.get_atom(name).cloned().unwrap_or(Value::Nil)
        })
    }
}

fn requires_primary_key(expr: &Expr) -> bool {
    expr.any(&mut |node| match node {
        Expr::Ref(reference) => matches!(reference.field, RefField::Aggregate(_)),
        Expr::Exists(_) | Expr::Parent(_) => true,
        _ => false,
    })
}
/// Replaces references to attributes by the values of the record.
fn replace_refs(expr: &Expr, record: &Record) -> Expr {
    expr.map(&mut |node| {
        let Expr::Ref(reference) = node else { return None };
        let RefField::Attribute(attribute) = &reference.field else { return None };
        let path: Vec<Value> = reference
            .relationship_path
            .iter()
            .chain(std::iter::once(&attribute.name))
            .map(|name| Value::Atom(*name))
            .collect();
        let value = Value::from(record).get_path(&path);
        // Values that are not there are left to whoever evaluates the expression.
        (!value.is_not_loaded()).then_some(Expr::Value(value))
    })
}
