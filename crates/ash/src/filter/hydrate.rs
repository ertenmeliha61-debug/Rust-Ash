//! Resolving the names in expressions (`Ash.Filter.hydrate_refs/2`).

use super::names::{Scope, check_public_path, operator, validate_refs};
use super::{HydrateContext, list_refs, move_expr_to_relationship_path};
use crate::data_layer::{DataLayer, Feature, simple::Simple};
use crate::error::{AshError, ErrorKind};
use crate::expr::function::{self, ArgType, Evaluated, FunctionRef, Overloads};
use crate::expr::template::contains_expr;
use crate::expr::{BoolOp, Call, CustomExpr, EvalOpts, Exists, FunctionExpr};
use crate::expr::{Operator, Ref, RefField, Template};
use crate::process::with_stack;
use crate::query::{Aggregate, AggregateOpts, Combination, Query, QueryCalculation};
use crate::resource::{
    AggregateDef, AggregateKind, AggregateTarget, Attribute, CalculationDef, ResourceRef,
};
use crate::{Atom, Expr, Keyword, Map, Resource, Result, TypeRef, Value, atom};
use std::sync::Arc;

/// Resolves names in an expression: refs, functions, operators, and custom expressions, and casts
/// literals to the types they are compared with (`Ash.Filter.hydrate_refs/2`).
///
/// Expressions that are resolved already stay as they are. `parent(..)` is resolved when the
/// context has a parent stack, and left alone otherwise.
pub fn hydrate_refs(expr: &Expr, context: &HydrateContext) -> Result<Expr> {
    Scope::new(context).hydrate(expr)
}

impl Scope<'_> {
    pub fn hydrate(&self, expr: &Expr) -> Result<Expr> {
        match expr {
            Expr::Value(Value::Expr(inner)) => self.hydrate(inner),
            Expr::Value(value) if contains_expr(value) => self.hydrate(&lift(value)),
            Expr::Value(_) => Ok(expr.clone()),
            Expr::Template(Template::Ref { path, name }) => match template_ref(path, name) {
                Some(reference) => self.hydrate_ref(&reference),
                None => Ok(expr.clone()),
            },
            Expr::Template(Template::Combinations(name)) => {
                let reference = Ref::new(RefField::Name(*name), vec![]);
                self.hydrate_ref(&Ref { combinations: true, ..reference })
            }
            Expr::Template(_) => Ok(expr.clone()),
            Expr::Ref(reference) => self.hydrate_ref(reference),
            expr => with_stack(|| self.hydrate_parts(expr)),
        }
    }
    fn hydrate_parts(&self, expr: &Expr) -> Result<Expr> {
        match expr {
            // These have none.
            Expr::Value(_) | Expr::Template(_) | Expr::Ref(_) => Ok(expr.clone()),
            Expr::Call(call) => self.resolve_call(call),
            Expr::Bool(..) => self.hydrate_bool(expr),
            Expr::Not(inner) => Ok(match self.hydrate(inner)? {
                Expr::Value(Value::Bool(value)) => (!value).into(),
                inner => inner.not(),
            }),
            Expr::Op(op) => {
                Ok(Expr::operator(op.op, self.hydrate(&op.left)?, self.hydrate(&op.right)?))
            }
            Expr::Function(call) if call.func.name() == atom!("if") => {
                self.hydrate_if(call.func, &call.args)
            }
            Expr::Function(call) => {
                let args = self.hydrate_all(&call.args)?;
                if call.func.name() == atom!("get_path") {
                    self.check_get_path(&args)?;
                }
                Ok(Expr::Function(Arc::new(FunctionExpr { args, ..(**call).clone() })))
            }
            Expr::Parent(inner) => match self.leave() {
                None => Ok(expr.clone()),
                Some(scope) => Ok(Expr::Parent(Arc::new(scope.hydrate(inner)?))),
            },
            Expr::UpsertConflict(RefField::Name(name)) => self.hydrate_upsert_conflict(expr, *name),
            Expr::UpsertConflict(field) => Ok(match &self.context.conflicting_upsert_values {
                Some(record) => record.value(field.name()).into(),
                None => expr.clone(),
            }),
            Expr::Exists(exists) => {
                self.hydrate_exists(exists, |scope, inner| scope.hydrate(inner))
            }
            Expr::Custom(custom) => Ok(Expr::Custom(Arc::new(CustomExpr {
                expression: self.hydrate(&custom.expression)?,
                simple_expression: custom
                    .simple_expression
                    .as_ref()
                    .map(|e| self.hydrate(e))
                    .transpose()?,
                ..(**custom).clone()
            }))),
            Expr::List(_) | Expr::Tuple(_) | Expr::Map(_) => {
                Ok(collapse(expr.try_map_children(&mut |e| self.hydrate(e))?))
            }
        }
    }
    fn hydrate_all(&self, exprs: &[Expr]) -> Result<Vec<Expr>> {
        exprs.iter().map(|e| self.hydrate(e)).collect()
    }

    fn hydrate_upsert_conflict(&self, expr: &Expr, name: Atom) -> Result<Expr> {
        let values = self.context.conflicting_upsert_values.as_ref();
        let resource = values.map(|record| record.resource).or(self.resource);
        let Some(resource) = resource else { return Ok(expr.clone()) };
        let attribute = resource
            .attribute(name)
            .ok_or_else(|| AshError::from(format!("Invalid reference {expr:?}")))?;
        Ok(match values {
            Some(record) => record.value(name).into(),
            None => Expr::UpsertConflict(RefField::Attribute(attribute.clone())),
        })
    }
    /// Resolves the operands of `and` and `or` from left to right, up to the one that decides the
    /// result on its own: `false` for `and`, `true` for `or`.
    fn hydrate_bool(&self, expr: &Expr) -> Result<Expr> {
        // Long chains nest on the left side, so that side is followed in a loop.
        let mut chain = vec![];
        let mut node = expr;
        while let Expr::Bool(op, left, right) = node {
            chain.push((*op, right));
            node = left;
        }
        let mut left = self.hydrate(node)?;
        while let Some((op, right)) = chain.pop() {
            let (decisive, neutral) = (op == BoolOp::Or, op == BoolOp::And);
            let is =
                |e: &Expr, value: bool| matches!(e, Expr::Value(Value::Bool(b)) if *b == value);
            if is(&left, decisive) {
                continue;
            }
            let right = self.hydrate(right)?;
            left = if is(&left, neutral) || is(&right, decisive) {
                right
            } else if is(&right, neutral) {
                left
            } else {
                Expr::Bool(op, Arc::new(left), Arc::new(right))
            };
        }
        Ok(left)
    }

    fn hydrate_if(&self, func: FunctionRef, args: &[Expr]) -> Result<Expr> {
        let Some([condition, then, otherwise]) = if_branches(args) else {
            return Err(function_arity_error("if", args.len(), &[2, 3]));
        };
        match self.hydrate(&condition)? {
            Expr::Value(value) if value.is_truthy() => self.hydrate(&then),
            Expr::Value(_) => self.hydrate(&otherwise),
            condition => {
                let args = vec![condition, self.hydrate(&then)?, self.hydrate(&otherwise)?];
                Ok(Expr::function(func, args))
            }
        }
    }

    // Refs

    fn hydrate_ref(&self, reference: &Ref) -> Result<Expr> {
        let mut reference = Ref { input: reference.input || self.public(), ..reference.clone() };
        if reference.combinations {
            if let (RefField::Name(name), Some(combination)) =
                (&reference.field, &self.context.first_combination)
            {
                match combination_field(self.resource, combination, *name)? {
                    Some(attribute) => reference.field = RefField::Attribute(Arc::new(attribute)),
                    None => {
                        return Err(format!("Invalid combination reference {reference:?}").into());
                    }
                }
            }
            return Ok(Expr::reference(reference));
        }
        let name = match &reference.field {
            RefField::Aggregate(aggregate) => {
                check_aggregate_support(aggregate.resource, &aggregate.kind, aggregate.related)?;
                return Ok(Expr::reference(self.with_resource(reference)));
            }
            RefField::Name(name) => *name,
            _ => return Ok(Expr::reference(self.with_resource(reference))),
        };
        let path = &reference.relationship_path;
        let Some(related) = self.related(path) else {
            let is_private = self.resource.is_some_and(|resource| resource.related(path).is_some());
            return Err(match is_private {
                true => format!("Invalid reference {reference:?} at relationship_path {path:?}"),
                false => format!("Invalid reference {reference:?}"),
            }
            .into());
        };
        let scope = self.on(Some(related));
        reference.resource = Some(related);
        if let Some(attribute) = scope.attribute(&name) {
            reference.field = RefField::Attribute(attribute.clone());
        } else if let Some(calculation) = scope.calculation(&name) {
            reference.field = RefField::Calculation(Arc::new(scope.resource_calculation(
                related,
                calculation,
                &Map::new(),
            )?));
        } else if let Some(aggregate) = scope.aggregate(&name) {
            reference.field =
                RefField::Aggregate(Arc::new(resource_aggregate(related, aggregate)?));
        } else if let Some(relationship) = scope.relationship(&name) {
            // A relationship stands for the primary key of the related record.
            let destination = relationship.destination();
            let [key] = destination.primary_key() else {
                reference.relationship_path.push(relationship.name);
                return Err(format!(
                    "Invalid reference {name} when hydrating relationship ref for {:?}. Require single attribute primary key.",
                    reference.relationship_path
                )
                .into());
            };
            let Some(attribute) = scope.on(Some(destination)).attribute(key) else {
                return Err(format!("Invalid reference {reference:?}").into());
            };
            reference.relationship_path.push(relationship.name);
            reference.resource = Some(destination);
            reference.field = RefField::Attribute(attribute.clone());
        } else {
            return Err(format!("Invalid reference {reference:?}").into());
        }
        Ok(Expr::reference(reference))
    }
    fn with_resource(&self, mut reference: Ref) -> Ref {
        if reference.resource.is_none() {
            reference.resource =
                self.resource.and_then(|r| r.related(&reference.relationship_path));
        }
        reference
    }
    /// A calculation of a resource, stored in the field with its name.
    pub fn resource_calculation(
        &self,
        resource: Resource,
        calculation: &CalculationDef,
        args: &Map,
    ) -> Result<QueryCalculation> {
        let mut result = QueryCalculation::from_resource_calculation(
            resource,
            calculation,
            args,
            self.context.source_context.as_ref(),
            !self.public(),
        )?;
        result.load = Some(calculation.name);
        if let Some(context) = &self.context.calculation_context {
            let source_context = std::mem::take(&mut result.context.base.source_context);
            result.context.base = crate::Context { source_context, ..context.clone() };
        }
        Ok(result)
    }

    // Exists

    /// Resolves the paths of an `exists`, and the expression in it with `inner`.
    pub fn hydrate_exists(
        &self,
        exists: &Exists,
        inner: impl FnOnce(&Scope<'_>, &Expr) -> Result<Expr>,
    ) -> Result<Expr> {
        let mut result = exists.clone();
        result.input = exists.input || self.public();
        let related = match &exists.resource {
            Some(resource) => resource.get(),
            None => {
                let resource = self.resource;
                self.validate_exists_paths(exists)?;
                result.at_path = expand_through_path(resource, &exists.at_path);
                let at = resource.and_then(|r| r.related(&result.at_path));
                result.path = expand_through_path(at, &exists.path);
                match at.and_then(|r| r.related(&result.path)) {
                    Some(related) => related,
                    None => return Err(invalid_exists_path(exists, resource)),
                }
            }
        };
        result.expr = inner(&self.enter(related), &exists.expr)?;
        Ok(Expr::Exists(Arc::new(result)))
    }
    fn validate_exists_paths(&self, exists: &Exists) -> Result<()> {
        let is_operator = |name: &Atom| {
            matches!(name.as_str(), "and" | "or" | "not") || Operator::from_symbol(name).is_some()
        };
        if exists.at_path.iter().chain(&exists.path).any(is_operator) {
            return Err(invalid_exists_syntax(exists, self.resource));
        }
        let related = self
            .resource
            .and_then(|r| r.related(&exists.at_path))
            .and_then(|r| r.related(&exists.path));
        match related {
            Some(_) => Ok(()),
            None => Err(invalid_exists_path(exists, self.resource)),
        }
    }

    // Calls

    /// Resolves a function or operator call by name.
    pub fn resolve_call(&self, call: &Call) -> Result<Expr> {
        if call.operator {
            return self.resolve_operator(call);
        }
        match (call.name.as_str(), &call.args[..]) {
            ("parent", [arg]) if call.relationship_path.is_empty() => {
                self.hydrate(&Expr::parent(arg.clone()))
            }
            ("upsert_conflict", [arg]) if call.relationship_path.is_empty() => match name_of(arg) {
                Some(name) => self.hydrate(&Expr::upsert_conflict(name)),
                None => Err(format!("Invalid reference {arg:?}").into()),
            },
            ("exists", [target, rest @ ..]) if rest.len() < 2 => {
                let expr = rest.first().cloned().unwrap_or_else(|| true.into());
                let (path, resource) = match resource_of(target) {
                    Some(resource) => (vec![], Some(resource)),
                    None => (path_of(target)?, None),
                };
                let at_path = call.relationship_path.clone();
                self.hydrate(&Expr::Exists(Arc::new(Exists {
                    path,
                    expr,
                    at_path,
                    resource,
                    input: self.public(),
                })))
            }
            (
                "count" | "first" | "sum" | "list" | "max" | "min" | "avg" | "custom_aggregate",
                _,
            ) => self.resolve_inline_aggregate(call),
            ("if", args) => {
                let func = function::builtin("if").ok_or_else(|| self.no_such_function(call))?;
                let mut args = args.to_vec();
                args.extend(call.named.as_ref().map(|named| named_to_expr(named)));
                self.hydrate_if(func, &args)
            }
            _ => {
                let scope = match call.relationship_path.is_empty() {
                    true => self.on(self.resource),
                    false => match self.related(&call.relationship_path) {
                        None => return Err(format!("Invalid reference {call:?}").into()),
                        related => self.on(related),
                    },
                };
                let resolved = scope.resolve_function(call)?;
                Ok(move_expr_to_relationship_path(&resolved, &call.relationship_path))
            }
        }
    }

    fn resolve_operator(&self, call: &Call) -> Result<Expr> {
        self.check_nested_expressions(&call.args)?;
        let no_such_operator =
            || AshError::new(ErrorKind::NoSuchOperator).with("operator", call.name);
        let op = operator(&call.name).ok_or_else(no_such_operator)?;
        let [left, right] = &call.args[..] else { return Err(no_such_operator()) };
        let (left, right) = (self.hydrate(left)?, self.hydrate(right)?);
        let mut refs = list_refs(&left, false, false);
        refs.extend(list_refs(&right, false, false));
        validate_refs(&refs, self.resource, &Expr::Call(Arc::new(call.clone())))?;
        self.finish_operator(op.build(left, right)?)
    }
    /// Lets the type that overloads an operator replace it, and checks that the data layer
    /// supports it.
    pub fn finish_operator(&self, built: Expr) -> Result<Expr> {
        let Expr::Op(op) = &built else { return Ok(built) };
        if let Some(replacement) = crate::types::resolver::operator_expression(op)
            && let Ok(replacement) = self.hydrate(&replacement)
        {
            return Ok(replacement);
        }
        if !self.can_filter(&built) {
            return Err(format!(
                "data layer `{}` does not support the operator {built:?}",
                self.data_layer_name()
            )
            .into());
        }
        Ok(built)
    }
    fn check_nested_expressions(&self, args: &[Expr]) -> Result<()> {
        match self.resource {
            Some(resource)
                if args.iter().any(Expr::is_expr)
                    && !crate::data_layer::can(resource, Feature::NestedExpressions) =>
            {
                Err("Datalayer does not support nested expressions".into())
            }
            _ => Ok(()),
        }
    }

    /// Resolves a call of a calculation, custom expression or function on this resource.
    fn resolve_function(&self, call: &Call) -> Result<Expr> {
        if let Some(resource) = self.resource
            && let Some(args) = calculation_args(call)
            && let Some(calculation) = self.calculation(&call.name)
        {
            let calculation = self.resource_calculation(resource, calculation, &args)?;
            return Ok(Expr::reference(Ref {
                resource: Some(resource),
                input: self.public(),
                ..Ref::new(RefField::Calculation(Arc::new(calculation)), vec![])
            }));
        }
        let mut args = call.args.clone();
        args.extend(call.named.as_ref().map(|named| named_to_expr(named)));
        if let Some(custom) = self.resolve_custom_expression(call.name, &args)? {
            return Ok(custom);
        }

        self.check_nested_expressions(&args)?;
        let args = self.hydrate_all(&args)?;
        if call.name == "get_path" {
            self.check_get_path(&args)?;
        }
        let refs: Vec<Ref> = args.iter().flat_map(|a| list_refs(a, false, false)).collect();
        validate_refs(&refs, self.resource, &Expr::Call(Arc::new(call.clone())))?;
        let func = self.function(&call.name).ok_or_else(|| self.no_such_function(call))?;
        match function::build(func, args)? {
            Expr::Function(built) if built.func.name() == func.name() => {
                self.finish_function(&built)
            }
            // The function built something else, which may have to be resolved itself.
            built if built.is_expr() => self.hydrate(&built),
            value => Ok(value),
        }
    }
    /// Evaluates a function that the data layer does not support right away, if that is possible.
    pub fn finish_function(&self, call: &Arc<FunctionExpr>) -> Result<Expr> {
        let expr = Expr::Function(call.clone());
        if self.can_filter(&expr) {
            return Ok(expr);
        }
        let unsupported = || -> AshError {
            format!(
                "data layer `{}` does not support the function {expr:?}",
                self.data_layer_name()
            )
            .into()
        };
        let opts = EvalOpts { unknown_on_unknown_refs: true, ..Default::default() };
        let mut args = Vec::with_capacity(call.args.len());
        for arg in &call.args {
            match crate::expr::eval_hydrated(arg, &opts) {
                Ok(Evaluated::Known(value)) => args.push(value),
                _ => return Err(unsupported()),
            }
        }
        match call.func.evaluate(&args, call)? {
            Evaluated::Known(value) => Ok(value.into()),
            Evaluated::Unknown => Err(unsupported()),
        }
    }
    fn no_such_function(&self, call: &Call) -> AshError {
        AshError::new(ErrorKind::NoSuchFunction)
            .with("function", call.name)
            .with("resource", self.resource)
            .with("could_be_calculation?", self.calculation(&call.name).is_some())
    }
    fn check_get_path(&self, args: &[Expr]) -> Result<()> {
        match args {
            [Expr::Ref(reference), path] if self.public() => match &reference.field {
                RefField::Attribute(attribute) => check_public_path(attribute, path),
                _ => Ok(()),
            },
            _ => Ok(()),
        }
    }

    fn resolve_custom_expression(&self, name: Atom, args: &[Expr]) -> Result<Option<Expr>> {
        let config = crate::config::get();
        let Some(module) = config.custom_expressions.iter().find(|m| m.name() == name) else {
            return Ok(None);
        };
        let signature = |signature: Vec<(TypeRef, Keyword)>| {
            signature.into_iter().map(|(type_, c)| ArgType::Type(type_, c)).collect()
        };
        let signatures = Overloads::new(module.arguments().into_iter().map(signature).collect());
        let arguments = (signatures.initialized().iter())
            .filter(|signature| signature.len() == args.len())
            .find_map(|signature| function::try_cast_arguments(signature, args, false));
        let Some(arguments) = arguments else { return Ok(None) };

        let simple = Simple.name();
        let data_layer = self.resource.map_or(simple, |r| r.data_layer().name());
        let Some(expression) = module.expression(data_layer, &arguments) else {
            return Err(format!(
                "Custom expression: `{}` returned `:unknown` for data layer `{data_layer}` for arguments `{arguments:?}`",
                module.module()
            )
            .into());
        };
        let expression = self.hydrate(&expression)?;
        let simple_expression = if data_layer == simple {
            Some(expression.clone())
        } else {
            module.expression(simple, &arguments).map(|e| self.hydrate(&e)).transpose()?
        };
        Ok(Some(Expr::Custom(Arc::new(CustomExpr {
            module: *module,
            arguments,
            expression,
            simple_expression,
        }))))
    }

    /// `count(comments, query: [filter: ..])` and the like.
    fn resolve_inline_aggregate(&self, call: &Call) -> Result<Expr> {
        let resource = self
            .related(&call.relationship_path)
            .ok_or_else(|| AshError::from(format!("Invalid reference {call:?}")))?;
        let target = call.args.first().cloned().unwrap_or(Expr::Value(Value::Nil));
        let (related, path, unrelated) = match resource_of(&target) {
            Some(related) => (related.get(), vec![], true),
            None => {
                let path = path_of(&target)?;
                let related = self.on(Some(resource)).related(&path).ok_or_else(|| {
                    AshError::from(format!(
                        "Expression `{call:?}` is invalid. `{target:?}` is not a valid relationship path from {resource:?}."
                    ))
                })?;
                (related, path, false)
            }
        };
        let mut options = match call.args.get(1) {
            None => vec![],
            Some(options) => keyword_items(options).ok_or_else(|| {
                AshError::from(format!("Aggregate options must be keyword list. In: {call:?}"))
            })?,
        };
        options.extend(call.named.clone().unwrap_or_default());

        let (opts, type_) = self.aggregate_opts(resource, related, &options)?;
        let kind = match call.name.as_str() {
            "count" => AggregateKind::Count,
            "first" => AggregateKind::First,
            "sum" => AggregateKind::Sum,
            "list" => AggregateKind::List,
            "max" => AggregateKind::Max,
            "min" => AggregateKind::Min,
            "avg" => AggregateKind::Avg,
            _ => AggregateKind::Custom(type_.ok_or_else(|| {
                AshError::framework("Must supply type when building a `custom` aggregate")
            })?),
        };
        check_aggregate_support(resource, &kind, !unrelated)?;
        let target = match unrelated {
            true => related.name().to_string(),
            false => path.iter().map(Atom::as_str).collect::<Vec<_>>().join("."),
        };
        let name = inline_aggregate_name(&kind, &target, &options);
        let opts = AggregateOpts { resource: unrelated.then_some(related), ..opts };
        let aggregate = Aggregate::new(resource, name, kind, path, opts)?;
        Ok(Expr::reference(Ref {
            resource: Some(resource),
            input: self.public(),
            ..Ref::new(RefField::Aggregate(Arc::new(aggregate)), call.relationship_path.clone())
        }))
    }
    fn aggregate_opts(
        &self,
        resource: Resource,
        related: Resource,
        options: &[(Atom, Expr)],
    ) -> Result<(AggregateOpts, Option<TypeRef>)> {
        let mut opts = AggregateOpts::default();
        // Whether the field exists is checked before the query.
        let field = options.iter().find(|(name, _)| *name == "field");
        if let Some(field) = field.and_then(|(_, option)| name_of(option)) {
            let scope = self.on(Some(related));
            if related.field(field).is_none() {
                return Err(crate::query::no_such_aggregate_field(related, field));
            }
            if scope.public() && !scope.is_field(&field) {
                return Err(super::names::no_such_field(field, Some(related)));
            }
        }
        // A `filter` replaces the whole query.
        let filter = options.iter().rev().find(|(name, _)| *name == "filter");
        if let Some((name, filter)) = filter {
            let query = vec![(*name, filter.clone())];
            opts.query = Some(Box::new(self.aggregate_query(resource, related, &query)?));
        }
        for (name, option) in options {
            let invalid = || -> AshError {
                format!("invalid value for the option {name:?} of an aggregate: {option:?}").into()
            };
            let value = option.to_value().unwrap_or(Value::Nil);
            if value.is_nil() && !option.is_expr() {
                continue;
            }
            match name.as_str() {
                "filter" => {}
                "query" if filter.is_some() => {}
                "query" => {
                    let query = keyword_items(option).ok_or_else(invalid)?;
                    opts.query = Some(Box::new(self.aggregate_query(resource, related, &query)?));
                }
                "field" => {
                    opts.field = Some(RefField::Name(name_of(option).ok_or_else(invalid)?));
                }
                "expr" => opts.expr = Some(option.clone()),
                "expr_type" => {
                    let (type_, constraints) = match &value {
                        Value::Tuple(parts)
                            if parts.len() == 2 && parts[1].as_keyword().is_some() =>
                        {
                            (&parts[0], parts[1].as_keyword().cloned().unwrap_or_default())
                        }
                        type_ => (type_, Keyword::new()),
                    };
                    let type_ = super::names::as_type(type_).ok_or_else(invalid)?;
                    opts.expr_type = Some((type_, constraints));
                }
                "arguments" => {
                    opts.arguments = to_map(option).ok_or_else(invalid)?;
                }
                "default" => opts.default = Some(value),
                "filterable?" => opts.filterable = value.as_bool(),
                "sortable?" => opts.sortable = value.as_bool(),
                "type" => opts.type_ = Some(super::names::as_type(&value).ok_or_else(invalid)?),
                "constraints" => {
                    opts.constraints = value.as_keyword().cloned().ok_or_else(invalid)?;
                }
                "implementation" => {
                    let Value::Opaque(implementation) = &value else { return Err(invalid()) };
                    let implementation = implementation
                        .downcast_ref::<Arc<dyn crate::resource::CustomAggregate>>()
                        .ok_or_else(invalid)?;
                    opts.implementation = Some(implementation.clone());
                }
                "read_action" => opts.read_action = value.as_atom(),
                "uniq?" => opts.uniq = value.is_truthy(),
                "include_nil?" => opts.include_nil = value.is_truthy(),
                "sensitive?" => opts.sensitive = value.is_truthy(),
                "authorize?" => opts.authorize = value.as_bool(),
                "tenant" => opts.tenant = Some(value),
                "join_filters" => {
                    let Expr::Map(filters) = lift_containers(option) else { return Err(invalid()) };
                    for (path, filter) in filters {
                        opts.join_filters.push((path_of(&path)?, filter));
                    }
                }
                "multitenancy" if value.as_text() == Some("bypass") => {
                    opts.multitenancy = Some(crate::resource::MultitenancyMode::Bypass);
                }
                _ => {
                    return Err(format!("unknown option {name:?} for an aggregate").into());
                }
            }
        }
        let type_ = opts.type_.clone();
        Ok((opts, type_))
    }
    /// The query of an inline aggregate. `parent(..)` in it refers to `resource`.
    fn aggregate_query(
        &self,
        resource: Resource,
        related: Resource,
        options: &[(Atom, Expr)],
    ) -> Result<Query> {
        let mut query = Query::new(related);
        for (name, option) in options {
            let value = option.to_value().unwrap_or(Value::Nil);
            if value.is_nil() && !option.is_expr() {
                continue;
            }
            query = match name.as_str() {
                "filter" => {
                    let context = HydrateContext {
                        public: self.public(),
                        source_context: self.context.source_context.clone(),
                        ..HydrateContext::new(related).with_parent_stack(vec![resource])
                    };
                    let filter = super::Filter::parse_with(related, option.clone(), &context)
                        .map_err(|error| error.at_path(&[Value::atom("filter")]))?;
                    // The base filter of the resource still applies.
                    query.filter = Some(match query.filter.take() {
                        Some(existing) => existing.add(filter, BoolOp::And)?,
                        None => filter,
                    });
                    query
                }
                "sort" => query.sort(sort_input(option)?),
                "distinct" => {
                    query.distinct = Some(crate::sort::parse(
                        related,
                        sort_input(option)?,
                        &HydrateContext::new(related),
                    )?);
                    query
                }
                "tenant" => query.set_tenant(value),
                "context" => match to_map(option) {
                    Some(context) => query.set_context(context),
                    None => return Err(format!("invalid context: {option:?}").into()),
                },
                "limit" => return Err("Cannot set limit on aggregate query".into()),
                "offset" if value.as_int() != Some(0) => {
                    return Err("Cannot set offset on aggregate query".into());
                }
                "offset" => query,
                _ => {
                    return Err(
                        format!("unknown option {name:?} for the query of an aggregate").into()
                    );
                }
            };
        }
        match query.to_error() {
            None => Ok(query),
            Some(error) => Err(error),
        }
    }
}

/// The options of an aggregate that make a difference are part of its name, so that different
/// aggregates over the same path are kept apart.
fn inline_aggregate_name(kind: &AggregateKind, target: &str, options: &[(Atom, Expr)]) -> Value {
    let options: Vec<String> = options
        .iter()
        .filter(|(_, value)| !value.is_nil())
        .map(|(name, value)| format!("{name}: {value:?}"))
        .collect();
    let options = match options.is_empty() {
        true => String::new(),
        false => format!("[{}]", options.join(", ")),
    };
    Value::from(format!("{}({target}{options})", kind.as_str()))
}

/// Fails when the data layer does not support a kind of aggregate.
pub(super) fn check_aggregate_support(
    resource: Resource,
    kind: &AggregateKind,
    related: bool,
) -> Result<()> {
    let feature = if related { Feature::Aggregate(kind) } else { Feature::AggregateUnrelated };
    if crate::data_layer::can(resource, feature) {
        return Ok(());
    }
    Err(AshError::new(ErrorKind::AggregatesNotSupported)
        .resource(resource)
        .with("feature", "using"))
}
/// An aggregate of a resource, stored in the field with its name.
pub(super) fn resource_aggregate(
    resource: Resource,
    aggregate: &AggregateDef,
) -> Result<Aggregate> {
    let related = matches!(aggregate.target, AggregateTarget::Relationship(_));
    check_aggregate_support(resource, &aggregate.kind, related)?;
    let mut result = Aggregate::from_resource_aggregate(resource, aggregate)?;
    result.load = Some(aggregate.name);
    Ok(result)
}

/// The type of a field of a combination query, as an attribute: one of the calculations of the
/// combination, or a selected attribute.
fn combination_field(
    resource: Option<Resource>,
    combination: &Combination,
    name: Atom,
) -> Result<Option<Attribute>> {
    if let Some(calculation) = combination.calculations.get(&name) {
        let Some(type_) = &calculation.type_ else {
            return Err(format!(
                "Calculation {calculation:?} must be added with a type to refer to it with `combinations/1`\n\nFor example:\n\n  calc(foo <> bar, type: :string)\n"
            )
            .into());
        };
        return Ok(Some(Attribute {
            constraints: calculation.constraints.clone(),
            ..Attribute::new(name, type_)
        }));
    }
    let Some((resource, attribute)) = resource.and_then(|r| Some((r, r.attribute(name)?))) else {
        return Ok(None);
    };
    let selected = combination.select.as_ref().is_some_and(|s| s.contains(&name))
        || resource.selected_by_default_attribute_names().contains(&name);
    if !selected {
        return Err(
            format!("{name} is not selected nor is it a calculation in the combinations.").into()
        );
    }
    Ok(Some(Attribute {
        constraints: attribute.constraints.clone(),
        ..Attribute::new(name, &attribute.type_)
    }))
}

/// Replaces relationships that go through other relationships with those.
pub(crate) fn expand_through_path(resource: Option<Resource>, path: &[Atom]) -> Vec<Atom> {
    let mut expanded = vec![];
    let mut current = resource;
    for name in path {
        let Some(relationship) = current.and_then(|r| r.relationship(*name)) else {
            expanded.push(*name);
            current = None;
            continue;
        };
        match &relationship.through_path {
            Some(through) => expanded.extend(expand_through_path(current, through)),
            None => expanded.push(*name),
        }
        current = Some(relationship.destination());
    }
    expanded
}

fn inspect_resource(resource: Option<Resource>) -> String {
    resource.map_or_else(|| "nil".into(), |r| format!("{r:?}"))
}
fn invalid_exists_syntax(exists: &Exists, resource: Option<Resource>) -> AshError {
    format!(
        "Invalid `exists/2` expression on {}.\n\n\
         The first argument to `exists/2` must be a relationship (or resource module), and the second must be a filter condition.\n\n\
         If you wrote something like `exists(foo.bar == \"bar\")`, use `exists(foo, bar == \"bar\")` instead.\n\n\
         Expression: {exists:?}",
        inspect_resource(resource)
    )
    .into()
}
fn invalid_exists_path(exists: &Exists, resource: Option<Resource>) -> AshError {
    let path: Vec<Atom> = exists.at_path.iter().chain(&exists.path).copied().collect();
    format!(
        "Invalid `exists/2` expression on {}.\n\n\
         Could not find a related resource at path {path:?}.\n\n\
         Ensure the relationship name is spelled correctly. The correct syntax is `exists(relationship, condition)`.\n\n\
         Expression: {exists:?}",
        inspect_resource(resource)
    )
    .into()
}
fn function_arity_error(name: &str, given: usize, allowed: &[usize]) -> AshError {
    let allowed: Vec<String> = allowed.iter().map(|n| format!(" . * {name}/{n}")).collect();
    format!("  No such function {name}/{given}. Did you mean one of:\n\n  {}\n", allowed.join("\n"))
        .into()
}

// Conversions between values and expressions

/// Turns containers that have expressions inside of them into expressions themselves.
pub(super) fn lift(value: &Value) -> Expr {
    if contains_expr(value) {
        lift_containers(&Expr::Value(value.clone()))
    } else {
        Expr::Value(value.clone())
    }
}
/// Turns the outermost container into an expression.
fn lift_containers(expr: &Expr) -> Expr {
    let Expr::Value(value) = expr else { return expr.clone() };
    match value {
        Value::Expr(inner) => (**inner).clone(),
        Value::List(items) => Expr::List(items.iter().map(lift).collect()),
        Value::Tuple(items) => Expr::Tuple(items.iter().map(lift).collect()),
        Value::Map(map) => Expr::Map(map.iter().map(|(k, v)| (lift(k), lift(v))).collect()),
        Value::Keyword(keyword) => {
            let item = |(k, v): &(Atom, Value)| Expr::Tuple(vec![Expr::value(*k), lift(v)]);
            Expr::List(keyword.iter().map(item).collect())
        }
        _ => expr.clone(),
    }
}
/// Containers without expressions become values again.
fn collapse(expr: Expr) -> Expr {
    match expr.to_value() {
        Some(value) => Expr::Value(value),
        None => expr,
    }
}
fn template_ref(path: &[Expr], name: &Expr) -> Option<Ref> {
    let path = path.iter().map(name_of).collect::<Option<Vec<Atom>>>()?;
    Some(Ref::new(RefField::Name(name_of(name)?), path))
}
/// The name that an expression consists of: an atom, a string or a ref.
pub(crate) fn name_of(expr: &Expr) -> Option<Atom> {
    match expr {
        Expr::Value(Value::Atom(name)) => Some(*name),
        Expr::Value(Value::Expr(inner)) => name_of(inner),
        Expr::Value(value) => value.as_str().map(Atom::new),
        Expr::Ref(reference) if reference.relationship_path.is_empty() => Some(reference.name()),
        _ => None,
    }
}
/// The resource that an expression names. Macros write a lazy reference to it.
pub(crate) fn resource_of(expr: &Expr) -> Option<ResourceRef> {
    match expr {
        Expr::Value(Value::Resource(resource)) => Some(ResourceRef::Resolved(*resource)),
        Expr::Value(Value::Opaque(resource)) => resource.downcast_ref().copied(),
        _ => None,
    }
}
/// A path of relationships written as an expression: `comments.author`, or a list of names.
pub(crate) fn path_of(expr: &Expr) -> Result<Vec<Atom>> {
    match expr {
        Expr::Ref(reference) => {
            let mut path = reference.relationship_path.clone();
            path.push(reference.name());
            Ok(path)
        }
        Expr::Value(Value::List(items)) => {
            items.iter().map(|item| path_of(&lift(item))).collect::<Result<Vec<_>>>().map(concat)
        }
        Expr::List(items) => items.iter().map(path_of).collect::<Result<Vec<_>>>().map(concat),
        expr => match name_of(expr) {
            Some(name) => Ok(vec![name]),
            None => Err(format!("`{expr:?}` is not a valid relationship path").into()),
        },
    }
}
fn concat(paths: Vec<Vec<Atom>>) -> Vec<Atom> {
    paths.into_iter().flatten().collect()
}
/// The entries of a keyword list, or of a list of pairs.
pub(crate) fn keyword_items(expr: &Expr) -> Option<Vec<(Atom, Expr)>> {
    match lift_containers(expr) {
        Expr::List(items) => items
            .iter()
            .map(|item| match lift_containers(item) {
                Expr::Tuple(pair) if pair.len() == 2 => match &pair[0] {
                    Expr::Value(Value::Atom(name)) => Some((*name, pair[1].clone())),
                    _ => None,
                },
                _ => None,
            })
            .collect(),
        _ => None,
    }
}
fn named_to_expr(named: &[(Atom, Expr)]) -> Expr {
    let values: Option<Keyword> =
        named.iter().map(|(name, e)| Some((*name, e.to_value()?))).collect();
    match values {
        Some(keyword) => Expr::Value(keyword.into()),
        None => Expr::List(
            named.iter().map(|(n, e)| Expr::Tuple(vec![Expr::value(*n), e.clone()])).collect(),
        ),
    }
}
/// A map, or keyword list, whose values may be expressions.
fn to_map(expr: &Expr) -> Option<Map> {
    match lift_containers(expr) {
        Expr::Map(items) => {
            items.into_iter().map(|(k, v)| Some((k.to_value()?, Value::expr(v)))).collect()
        }
        other => {
            Some(keyword_items(&other)?.into_iter().map(|(k, v)| (k, Value::expr(v))).collect())
        }
    }
}
/// The arguments of a call that may be a calculation: a single keyword list.
/// Whether there is a function or custom expression with this name for a resource.
pub(crate) fn is_function(resource: Resource, name: &str) -> bool {
    let custom = || crate::config::get().custom_expressions.iter().any(|m| m.name() == name);
    matches!(name, "parent" | "exists" | "upsert_conflict")
        || Scope::new(&HydrateContext::new(resource)).function(name).is_some()
        || custom()
}
fn calculation_args(call: &Call) -> Option<Map> {
    let named = match (&call.args[..], &call.named) {
        ([], Some(named)) => named.clone(),
        ([arg], None) => keyword_items(arg)?,
        _ => return None,
    };
    Some(named.into_iter().map(|(name, value)| (name, Value::expr(value))).collect())
}
/// The condition, and the results for when it is true and when it is not.
fn if_branches(args: &[Expr]) -> Option<[Expr; 3]> {
    let nil = || Expr::Value(Value::Nil);
    match args {
        [condition, then, otherwise] => Some([condition.clone(), then.clone(), otherwise.clone()]),
        [condition, then] => {
            if let Some(blocks) = keyword_items(then).filter(|b| !b.is_empty()) {
                let block =
                    |name: &str| blocks.iter().find(|(n, _)| *n == name).map(|(_, e)| e.clone());
                if let Some(then) = block("do") {
                    return Some([condition.clone(), then, block("else").unwrap_or_else(nil)]);
                }
            }
            Some([condition.clone(), then.clone(), nil()])
        }
        _ => None,
    }
}
/// A sort given as an option: a name, or a list of names or pairs of names and directions.
fn sort_input(expr: &Expr) -> Result<crate::sort::SortInput> {
    crate::sort::SortInput::from_expr(expr)
}
