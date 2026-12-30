use crate::error::TypeError;
use crate::expr::Expr;
use crate::gettext::error_message;
use crate::load::LoadStatement;
use crate::resource::calculation::{Calculation, type_expr};
use crate::resource::{Argument, CalculationDef, DefaultValue, Filterable, MultitenancyMode};
use crate::{
    AshError, Atom, CalculationContext, Context, ErrorKind, Keyword, Map, Query, Resource, Result,
    TypeRef, Value,
};
use std::sync::Arc;

/// A calculation in a query: a calculation of the resource with its arguments, or an ad hoc one.
#[derive(Clone)]
pub struct QueryCalculation {
    /// The key of the result. Any value for ad hoc calculations.
    pub name: Value,
    pub module: Arc<dyn Calculation>,
    pub type_: Option<TypeRef>,
    pub constraints: Keyword,
    pub context: CalculationContext,
    /// The field of the record that holds the result; `None` to use `record.calculations`.
    pub load: Option<Atom>,
    /// The name of the calculation of the resource that this was made from.
    pub calc_name: Option<Atom>,
    pub required_loads: LoadStatement,
    pub select: Vec<Atom>,
    pub filterable: Filterable,
    pub sortable: bool,
    pub sensitive: bool,
    pub authorize: bool,
    pub allow_nil: bool,
    pub async_: bool,
    pub multitenancy: Option<MultitenancyMode>,
}
impl QueryCalculation {
    /// `Ash.Query.Calculation.new/5`
    pub fn new(
        name: impl Into<Value>,
        module: Arc<dyn Calculation>,
        type_: Option<TypeRef>,
        constraints: Keyword,
    ) -> Result<Self> {
        module.init()?;
        let constraints = match &type_ {
            Some(type_) => crate::types::init(type_, constraints)?,
            None => constraints,
        };
        Ok(QueryCalculation {
            name: name.into(),
            module,
            context: CalculationContext {
                base: Default::default(),
                resource: None,
                type_: type_.clone(),
                constraints: constraints.clone(),
                arguments: Default::default(),
            },
            type_,
            constraints,
            load: None,
            calc_name: None,
            required_loads: Default::default(),
            select: vec![],
            filterable: Filterable::Yes,
            sortable: true,
            sensitive: false,
            authorize: false,
            allow_nil: true,
            async_: false,
            multitenancy: None,
        })
    }
    /// A calculation of a resource, with its arguments cast and validated
    /// (`Ash.Query.Calculation.from_resource_calculation/3`). `source_context` is the context of
    /// the query it is used in. Arguments can only be expressions when `allow_expr` is set.
    pub fn from_resource_calculation(
        resource: Resource,
        calculation: &CalculationDef,
        args: &Map,
        source_context: Option<&Map>,
        allow_expr: bool,
    ) -> Result<Self> {
        let arguments = validate_calculation_arguments(calculation, args, allow_expr)?;
        let context = CalculationContext {
            base: Context {
                source_context: source_context.cloned().unwrap_or_default(),
                ..Default::default()
            },
            resource: Some(resource),
            type_: Some(calculation.type_.clone()),
            constraints: calculation.constraints.clone(),
            arguments,
        };
        Ok(QueryCalculation {
            name: Value::Atom(calculation.name),
            module: calculation.calculation.clone(),
            type_: Some(calculation.type_.clone()),
            constraints: calculation.constraints.clone(),
            context,
            load: None,
            calc_name: Some(calculation.name),
            required_loads: calculation.load.clone(),
            select: vec![],
            filterable: calculation.filterable,
            sortable: calculation.sortable,
            sensitive: calculation.sensitive,
            authorize: calculation.authorize,
            allow_nil: calculation.allow_nil,
            async_: calculation.async_,
            multitenancy: calculation.multitenancy,
        })
    }
    /// A calculation of an expression.
    pub fn from_expr(
        name: impl Into<Value>,
        expr: Expr,
        type_: Option<TypeRef>,
        constraints: Keyword,
    ) -> Result<Self> {
        QueryCalculation::new(
            name,
            Arc::new(crate::resource::calculation::builtins::Expression { expr }),
            type_,
            constraints,
        )
    }
    /// The expression that a data layer can run, with the arguments filled in. `None` when the
    /// calculation has no expression.
    pub fn expression(&self) -> Option<Expr> {
        self.module
            .has_expression()
            .then(|| crate::resource::calculation::expression(&*self.module, &self.context))
    }
    /// Asks the calculation what has to be loaded for it, and adds that to `extra`
    /// (`Ash.Query.select_and_load_calc/3`).
    pub(crate) fn with_required_loads(mut self, query: &Query, extra: LoadStatement) -> Self {
        let mut context = self.context.clone();
        context.base.source_context = query.context.clone();
        let mut loads = self.module.load(query, &context);
        loads.extend(extra);
        self.required_loads = loads;
        self
    }
}
impl PartialEq for QueryCalculation {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.module.name() == other.module.name()
            && self.module.opts() == other.module.opts()
            && self.type_ == other.type_
            && self.context.arguments == other.context.arguments
    }
}
impl std::fmt::Debug for QueryCalculation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let arguments = &self.context.arguments;
        match self.calc_name {
            Some(name) if arguments.is_empty() => write!(f, "{name}"),
            Some(name) => write!(f, "{name}({:?})", arguments_to_keyword(arguments)),
            None if arguments.is_empty() => f.write_str(&self.module.describe()),
            None => write!(f, "{} - {arguments:?}", self.module.describe()),
        }
    }
}
fn arguments_to_keyword(arguments: &Map) -> Keyword {
    arguments
        .iter()
        .filter_map(|(name, value)| Some((Atom::new(name.as_text()?), value.clone())))
        .collect()
}

/// Whether a value is, or contains, an expression that has to be evaluated (`Ash.Expr.expr?/1`).
pub(crate) fn contains_expr(value: &Value) -> bool {
    match value {
        Value::Expr(expr) => expr.is_expr(),
        Value::List(items) | Value::Tuple(items) => items.iter().any(contains_expr),
        Value::Map(map) => map.iter().any(|(k, v)| contains_expr(k) || contains_expr(v)),
        Value::Keyword(keyword) => keyword.iter().any(|(_, v)| contains_expr(v)),
        _ => false,
    }
}

/// Casts the arguments of a calculation and fills in defaults
/// (`Ash.Query.validate_calculation_arguments/3`). The result has every argument.
///
/// When one argument is an expression, the others are wrapped in `type(..)`, so that a data layer
/// sees the types of all of them.
pub fn validate_calculation_arguments(
    calculation: &CalculationDef,
    args: &Map,
    allow_expr: bool,
) -> Result<Map> {
    let invalid = |field: Atom, message: &str, value: &Value| {
        AshError::new(ErrorKind::InvalidCalculationArgument)
            .field(field)
            .with("calculation", calculation.name)
            .message(message)
            .value(value.clone())
    };
    let has_expr = args.values().any(contains_expr);
    let mut values = Map::new();
    for (key, value) in args {
        let name = key.as_text();
        if name == Some("as") {
            continue;
        }
        let argument = name
            .and_then(|name| calculation.arguments.iter().find(|a| a.name.as_str() == name))
            .ok_or_else(|| {
                let inputs: Vec<Atom> = calculation.arguments.iter().map(|a| a.name).collect();
                AshError::new(ErrorKind::NoSuchInput)
                    .with("calculation", calculation.name)
                    .with("input", key.clone())
                    .with("inputs", inputs)
            })?;
        let typed = |value: Value, casted: bool| {
            Value::expr(type_expr(
                Expr::value(value),
                &argument.type_,
                &argument.constraints,
                casted,
            ))
        };
        if contains_expr(value) {
            if !(argument.allow_expr && allow_expr) {
                return Err(invalid(argument.name, "does not support expressions", value));
            }
            values.put(argument.name, typed(value.clone(), false));
            continue;
        }
        let casted = if value.is_nil() {
            Value::Nil
        } else {
            let value = crate::types::handle_indexed_maps(&argument.type_, value.clone());
            crate::types::cast(&argument.type_, value.clone(), &argument.constraints)
                .map_err(|error| calculation_argument_error(calculation, argument, &value, error))?
        };
        if casted.is_nil() && !argument.allow_nil {
            return Err(invalid(argument.name, error_message("is required"), value));
        }
        let casted = if has_expr && !casted.is_nil() { typed(casted, true) } else { casted };
        values.put(argument.name, casted);
    }
    for argument in &calculation.arguments {
        if values.get_atom(argument.name).is_none() {
            let default = argument.default.as_ref().map_or(Value::Nil, DefaultValue::resolve);
            if default.is_nil() && !argument.allow_nil {
                return Err(invalid(argument.name, error_message("is required"), &Value::Nil));
            }
            values.put(argument.name, default);
        }
    }
    Ok(values)
}

fn calculation_argument_error(
    calculation: &CalculationDef,
    argument: &Argument,
    value: &Value,
    error: TypeError,
) -> AshError {
    let mut errors: Vec<AshError> = error
        .into_details()
        .into_iter()
        .map(|detail| match detail {
            Ok(detail) => AshError::new(ErrorKind::InvalidCalculationArgument)
                .field(argument.name)
                .with("calculation", calculation.name)
                .message(detail.message)
                .value(value.clone())
                .vars(&detail.vars),
            Err(error) => error,
        })
        .collect();
    if errors.len() == 1 { errors.remove(0) } else { crate::error::to_error_class(errors) }
}
