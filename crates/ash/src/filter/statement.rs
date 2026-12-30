//! Parsing of filter statements: maps and keyword lists such as `%{title: %{eq: "x"}, or: [..]}`.

use super::boolean::{negate, optimized};
use super::hydrate::{keyword_items, lift, resource_aggregate};
use super::names::{Scope, invalid_value, no_such_field, operator, validate_refs};
use super::parse::InputName;
use super::{Filter, FilterInput, list_refs, move_expr_to_relationship_path};
use crate::data_layer::Feature;
use crate::error::{AshError, ErrorKind};
use crate::expr::function;
use crate::expr::{BoolOp, Call, Ref, RefField};
use crate::process::with_stack;
use crate::resource::{Attribute, CalculationDef, Relationship, RelationshipType};
use crate::{Atom, Expr, Keyword, Map, Resource, Result, Value};
use std::collections::HashSet;
use std::sync::Arc;

fn and(left: Expr, right: Expr) -> Expr {
    optimized(BoolOp::And, left, right)
}
/// The form of a statement that nothing was added to. `nil` does not match anything.
fn simplified(statement: Expr) -> Expr {
    and(true.into(), statement)
}
/// Whether a key combines statements, instead of naming a field.
fn is_logical(key: &str) -> bool {
    matches!(key, "and" | "or" | "not")
}

impl Scope<'_> {
    /// Parses a statement about `self.resource`. The refs in the result start at `self.root`.
    pub fn parse(&self, input: &FilterInput) -> Result<Expr> {
        match input {
            FilterInput::Filter(filter) => Ok(self.move_filter(filter)),
            input => self.add_input(true.into(), input),
        }
    }
    fn parse_statement(&self, statement: &Value) -> Result<Expr> {
        self.add(true.into(), statement)
    }
    fn parse_expr_statement(&self, statement: &Expr) -> Result<Expr> {
        // What is known to be `nil`, such as `^context(:flag) == true` without a flag.
        if statement.is_nil() {
            return Ok(statement.clone());
        }
        self.add_expr(true.into(), statement)
    }
    fn move_filter(&self, filter: &Filter) -> Expr {
        let expression = filter.expression.clone().unwrap_or_else(|| true.into());
        move_expr_to_relationship_path(&expression, &self.path)
    }

    fn add_input(&self, expression: Expr, input: &FilterInput) -> Result<Expr> {
        match input {
            FilterInput::Filter(filter) => Ok(and(expression, self.move_filter(filter))),
            FilterInput::List(items) => with_stack(|| {
                items.iter().try_fold(expression, |expr, item| self.add_input(expr, item))
            }),
            FilterInput::Map(map) => Ok(and(expression, self.parse_map(map)?)),
            FilterInput::Keyword(keyword) => self.add_entries(expression, keyword),
            FilterInput::Expr(expr) => self.add_expr(expression, expr),
        }
    }
    /// Adds a statement to the ones before it. The ones in a list are added one after the other.
    fn add(&self, expression: Expr, statement: &Value) -> Result<Expr> {
        let parsed = match statement {
            Value::List(items) => {
                return with_stack(|| {
                    items.iter().try_fold(expression, |expr, item| self.add(expr, item))
                });
            }
            Value::Keyword(keyword) => return self.add_entries(expression, keyword),
            Value::Expr(expr) => return with_stack(|| self.add_expr(expression, expr)),
            // A record stands for its primary key.
            Value::Record(record) if self.resource.is_some() => {
                let key = self.resource.map(|r| r.primary_key()).unwrap_or_default();
                return key.iter().try_fold(expression, |expr, name| {
                    let value = record.get(*name).cloned().unwrap_or(Value::Nil);
                    Ok(and(expr, self.parse_entry(&Value::Atom(*name), &value, false)?))
                });
            }
            Value::Bool(value) => (*value).into(),
            Value::Map(map) => self.parse_map(map)?,
            Value::Tuple(pair) if pair.len() == 2 => {
                return self.add_entry(expression, &pair[0], &pair[1], true);
            }
            value => return Err(AshError::new(ErrorKind::InvalidFilterValue).value(value)),
        };
        Ok(and(expression, parsed))
    }
    fn add_entries(&self, expression: Expr, keyword: &Keyword) -> Result<Expr> {
        keyword.iter().try_fold(expression, |expr, (key, value)| {
            self.add_entry(expr, &Value::Atom(*key), value, true)
        })
    }
    fn add_expr(&self, expression: Expr, statement: &Expr) -> Result<Expr> {
        match statement {
            Expr::Value(value) => self.add(expression, value),
            Expr::List(items) => with_stack(|| {
                items.iter().try_fold(expression, |expr, item| self.add_expr(expr, item))
            }),
            statement => Ok(and(expression, with_stack(|| self.parse_expr(statement))?)),
        }
    }
    fn parse_map(&self, map: &Map) -> Result<Expr> {
        map.iter()
            .try_fold(true.into(), |expr, (key, value)| self.add_entry(expr, key, value, false))
    }
    /// Adds `key: value`. Statements about the record that a relationship to a primary key leads to
    /// are added one after the other, so that they are evaluated after the ones before them.
    fn add_entry(
        &self,
        expression: Expr,
        key: &Value,
        value: &Value,
        could_be_function: bool,
    ) -> Result<Expr> {
        if let Some(name) = key.as_text().filter(|name| !is_logical(name))
            && let Some(relationship) = self.relationship(name)
            && let Some((scope, statement)) = self.key_statement(relationship, value)
        {
            return with_stack(|| scope.add(expression, &statement));
        }
        let parsed = with_stack(|| self.parse_entry(key, value, could_be_function))?;
        Ok(and(expression, parsed))
    }
    fn parse_expr(&self, expr: &Expr) -> Result<Expr> {
        match expr {
            Expr::Map(items) => items.iter().try_fold(true.into(), |expr, (key, value)| {
                self.add_entry(expr, &Value::expr(key.clone()), &Value::expr(value.clone()), false)
            }),
            Expr::Tuple(pair) if pair.len() == 2 => {
                self.parse_entry(&Value::expr(pair[0].clone()), &Value::expr(pair[1].clone()), true)
            }
            Expr::Bool(op, ..) => {
                // Chains nest on the left side, so that side is followed in a loop.
                let mut operands = vec![];
                let mut first = expr;
                while let Expr::Bool(inner, left, right) = first
                    && inner == op
                {
                    operands.push(&**right);
                    first = left;
                }
                operands.push(first);
                let statements = operands.into_iter().rev().map(|e| self.parse_expr_statement(e));
                let statements = statements.collect::<Result<Vec<_>>>()?;
                self.check_alternatives(*op, &statements)?;
                // Every operator is parsed as a statement of its own, the outermost by the caller.
                let mut statements = statements.into_iter();
                let first = [statements.next(), statements.next()].into_iter().flatten();
                let join = |left, right| optimized(*op, left, right);
                let joined = first.reduce(join).unwrap_or_else(|| true.into());
                Ok(statements.fold(joined, |left, right| join(simplified(left), right)))
            }
            Expr::Not(inner) => Ok(negate(self.parse_expr_statement(inner)?)),
            Expr::Exists(exists) => {
                if !exists.related()
                    && let Some(resource) = self.resource
                    && !crate::data_layer::can(resource, Feature::ExistsUnrelated)
                {
                    return Err(AshError::framework(
                        "Data layer does not support unrelated exists expressions",
                    ));
                }
                let exists =
                    self.hydrate_exists(exists, |scope, inner| scope.parse_expr_statement(inner))?;
                Ok(move_expr_to_relationship_path(&exists, &self.path))
            }
            Expr::Ref(reference) => {
                let reference = Ref { bare: Some(true), ..(**reference).clone() };
                self.resolve(&Expr::reference(reference))
            }
            expr => self.resolve(expr),
        }
    }
    /// Resolves an expression whose refs start at `self.resource`.
    fn resolve(&self, expr: &Expr) -> Result<Expr> {
        let resolved = self.hydrate(expr)?;
        if self.path.is_empty() {
            return Ok(resolved);
        }
        let moved = move_expr_to_relationship_path(&resolved, &self.path);
        validate_refs(&list_refs(&moved, false, false), self.root, expr)?;
        Ok(moved)
    }
    /// Alternatives for the same resource have to be supported by its data layer.
    fn check_alternatives(&self, op: BoolOp, statements: &[Expr]) -> Result<()> {
        if op == BoolOp::And {
            return Ok(());
        }
        let mut seen: HashSet<Resource> = HashSet::new();
        for statement in statements {
            let refs = list_refs(statement, false, false);
            let resources: HashSet<Resource> =
                refs.into_iter().filter_map(|r| r.resource).collect();
            for resource in resources {
                if !seen.insert(resource)
                    && !crate::data_layer::can(resource, Feature::BooleanFilter)
                {
                    return Err(format!(
                        "Data layer for {resource:?} does not support boolean filters"
                    )
                    .into());
                }
            }
        }
        Ok(())
    }

    /// Parses `key: value`. With `could_be_function`, as in keyword lists, a tuple is a list of
    /// arguments for the function or calculation called `key`.
    fn parse_entry(&self, key: &Value, value: &Value, could_be_function: bool) -> Result<Expr> {
        if let Value::Expr(key) = key {
            return self.parse_ref_entry(key, value);
        }
        let Some(name) = key.as_text() else {
            let entry = Value::tuple([key.clone(), value.clone()]);
            return Err(AshError::new(ErrorKind::InvalidFilterValue).value(entry));
        };
        match (name, value) {
            ("not", _) => return Ok(negate(self.parse_statement(value)?)),
            ("or", _) => return self.parse_joined(value, BoolOp::Or),
            ("and", _) => return self.parse_joined(value, BoolOp::And),
            ("is_nil", Value::Atom(_) | Value::Str(_)) if could_be_function => {
                let predicate = Value::map(Map::new().with("is_nil", true));
                return self.parse_entry(value, &predicate, could_be_function);
            }
            ("is_nil", Value::Nil | Value::Bool(_)) if could_be_function => {
                return Err(no_such_field(value.clone(), self.resource));
            }
            ("fragment", _)
                if matches!(key, Value::Atom(_))
                    && (self.context.public || !self.is_field(name)) =>
            {
                return Err(AshError::framework(
                    "Cannot use fragment outside of expression syntax",
                ));
            }
            _ => {}
        }
        if let (Value::Tuple(args), true) = (value, could_be_function) {
            return self.parse_function_entry(key, name, args);
        }
        self.parse_field(key, name, value)
    }
    /// `not_eq`-like predicates on a ref that is used as a key.
    fn parse_ref_entry(&self, key: &Expr, value: &Value) -> Result<Expr> {
        match self.hydrate(key)? {
            Expr::Ref(reference) => {
                let resource = reference.resource.or(self.resource);
                let mut scope = self.on(resource);
                scope.path.extend(&reference.relationship_path);
                scope.parse_predicates(&reference.field, value)
            }
            key => Err(AshError::new(ErrorKind::InvalidFilterValue).value(Value::expr(key))),
        }
    }
    /// The statements of an `and` or `or`: a list, or a map with indexes as keys, as sent by forms.
    fn parse_joined(&self, statements: &Value, op: BoolOp) -> Result<Expr> {
        let parsed: Vec<Expr> = match statements {
            Value::Expr(expr) => match &**expr {
                Expr::List(items) => {
                    let statements = items.iter().map(|item| self.parse_expr_statement(item));
                    statements.collect::<Result<_>>()?
                }
                expr => vec![self.parse_expr_statement(expr)?],
            },
            Value::List(items) => {
                items.iter().map(|item| self.parse_statement(item)).collect::<Result<_>>()?
            }
            Value::Keyword(entries) => entries
                .iter()
                .map(|(key, value)| {
                    self.parse_entry(&Value::Atom(*key), value, true).map(simplified)
                })
                .collect::<Result<_>>()?,
            Value::Map(map) => match indexed(map) {
                Some(items) => {
                    let statements = items.into_iter().map(|item| self.parse_statement(item));
                    statements.collect::<Result<_>>()?
                }
                None => vec![self.parse_statement(statements)?],
            },
            _ => vec![],
        };
        if parsed.is_empty() {
            let statements = match statements {
                Value::Map(_) => Value::from(Vec::<Value>::new()),
                statements => statements.clone(),
            };
            return Err(invalid_value(statements, "expected a non-empty list or map"));
        }
        self.check_alternatives(op, &parsed)?;
        let join = |left, right| optimized(op, left, right);
        Ok(parsed.into_iter().reduce(join).unwrap_or_else(|| true.into()))
    }
    /// `[contains: {expr(title), "x"}]`, or `[full_name: {[separator: " "], [eq: "x"]}]`.
    fn parse_function_entry(&self, key: &Value, name: &str, args: &[Value]) -> Result<Expr> {
        if let Some(func) = self.function(name) {
            let args = args
                .iter()
                .map(|arg| self.hydrate(&lift(arg)))
                .map(|arg| Ok(move_expr_to_relationship_path(&arg?, &self.path)))
                .collect::<Result<Vec<_>>>()?;
            let call = Expr::call(func.name(), args.clone());
            validate_refs(&list_refs(&call, false, false), self.root, &call)?;
            return match function::build(func, args)? {
                Expr::Function(built) => self.finish_function(&built),
                built => Ok(built),
            };
        }
        if let ([args, statement], Some(calculation)) = (args, self.calculation(name)) {
            return self.parse_calculation(calculation, args, statement);
        }
        // The tuple is a predicate, as in `[title: {:eq, "x"}]`.
        self.parse_field(key, name, &Value::list([Value::tuple(args.iter().cloned())]))
    }

    fn parse_field(&self, key: &Value, name: &str, value: &Value) -> Result<Expr> {
        if let Some(relationship) = self.relationship(name) {
            return self.parse_relationship(relationship, value);
        }
        if let Some(attribute) = self.attribute(name) {
            return self.parse_predicates(&RefField::Attribute(attribute.clone()), value);
        }
        if let (Some(resource), Some(aggregate)) = (self.resource, self.aggregate(name)) {
            let aggregate = resource_aggregate(resource, aggregate)?;
            return self.parse_predicates(&RefField::Aggregate(Arc::new(aggregate)), value);
        }
        if let Some(calculation) = self.calculation(name) {
            let (input, value) = take_input(value);
            return self.parse_calculation(calculation, &input, &value);
        }
        Err(no_such_field(key, self.resource))
    }
    fn parse_calculation(
        &self,
        calculation: &CalculationDef,
        input: &Value,
        statement: &Value,
    ) -> Result<Expr> {
        let resource = self.resource.ok_or_else(|| no_such_field(calculation.name, None))?;
        let mut args = match input {
            Value::Nil => Map::new(),
            Value::Map(map) => (**map).clone(),
            input => match keyword_items(&Expr::Value(input.clone())) {
                Some(items) => items.into_iter().map(|(k, v)| (k, Value::expr(v))).collect(),
                None => return Err(invalid_value(input, "calculation input must be a map")),
            },
        };
        if let Some(transform) = &self.context.ref_transformer {
            args = args
                .into_iter()
                .map(|(key, value)| {
                    let name = key.as_text().and_then(|argument| {
                        let calculation = calculation.name;
                        let name = InputName::CalculationArgument { calculation, argument };
                        transform(resource, name)
                    });
                    (name.map_or(key, Value::Atom), value)
                })
                .collect();
        }
        let calculation = self.resource_calculation(resource, calculation, &args)?;
        self.parse_predicates(&RefField::Calculation(Arc::new(calculation)), statement)
    }

    /// The scope of the related records, and their primary key when it is a single attribute.
    fn at_relationship(
        &self,
        relationship: &Relationship,
    ) -> (Self, Option<&'static Arc<Attribute>>) {
        let destination = relationship.destination();
        let scope = match &relationship.through_path {
            Some(through) => self.at(through, destination),
            None => self.at(&[relationship.name], destination),
        };
        let key = match destination.primary_key() {
            [key] => scope.attribute(key),
            _ => None,
        };
        (scope, key)
    }
    /// The statement about the related record when the relationship refers to its primary key.
    fn key_statement(&self, relationship: &Relationship, value: &Value) -> Option<(Self, Value)> {
        let (scope, key) = self.at_relationship(relationship);
        let key = key.filter(|key| Some(key.name) == relationship.destination_attribute)?;
        let is_statement = matches!(value, Value::Map(_) | Value::Keyword(_) | Value::List(_));
        if !is_statement || relationship.type_ == RelationshipType::ManyToMany {
            return None;
        }
        let statement = scope.name_key_predicates(value, key);
        Some((scope, statement))
    }
    fn parse_relationship(&self, relationship: &Relationship, value: &Value) -> Result<Expr> {
        let destination = relationship.destination();
        if let Some((scope, statement)) = self.key_statement(relationship, value) {
            return scope.parse_statement(&statement);
        }
        let (scope, key) = self.at_relationship(relationship);
        match value {
            Value::Map(_)
            | Value::Keyword(_)
            | Value::List(_)
            | Value::Record(_)
            | Value::Expr(_) => scope.parse_statement(value),
            value => {
                let invalid = || {
                    invalid_value(
                        format!("{value:?}"),
                        format!(
                            "a single value must be castable to the primary key of the resource: {destination:?}"
                        ),
                    )
                };
                let key = key.ok_or_else(invalid)?;
                let value = crate::types::cast_input(&key.type_, value.clone(), &key.constraints)
                    .map_err(|_| invalid())?;
                scope.parse_entry(&Value::Atom(key.name), &value, false)
            }
        }
    }
    /// Predicates given directly for a relationship, as in `author: [eq: id]`, are about its
    /// primary key: `author: [id: [eq: id]]`. Everything else is a statement about the related
    /// record.
    fn name_key_predicates(&self, statement: &Value, key: &Attribute) -> Value {
        with_stack(|| self.name_predicates_in(statement, key))
    }
    fn name_predicates_in(&self, statement: &Value, key: &Attribute) -> Value {
        let entry = |name: &Value, value: &Value| -> (Value, Value) {
            match name.as_text() {
                Some(logical) if is_logical(logical) => {
                    let value = match value {
                        Value::List(items) => Value::list(
                            items.iter().map(|item| self.name_key_predicates(item, key)),
                        ),
                        value => self.name_key_predicates(value, key),
                    };
                    (name.clone(), value)
                }
                Some(text)
                    if !self.is_field(text)
                        && !(matches!(value, Value::Tuple(_)) && self.function(text).is_some()) =>
                {
                    let predicate = Map::from_iter([(name.clone(), value.clone())]);
                    (Value::Atom(key.name), Value::map(predicate))
                }
                _ => (name.clone(), value.clone()),
            }
        };
        match statement {
            Value::Map(map) if indexed(map).is_some() => Value::map(
                map.iter().map(|(k, v)| (k.clone(), self.name_key_predicates(v, key))).collect(),
            ),
            Value::Map(map) => Value::List(Arc::new(
                map.iter().map(|(k, v)| Value::map(Map::from_iter([entry(k, v)]))).collect(),
            )),
            Value::Keyword(keyword) => Value::List(Arc::new(
                keyword
                    .iter()
                    .map(|(k, v)| {
                        let (k, v) = entry(&Value::Atom(*k), v);
                        Value::tuple([k, v])
                    })
                    .collect(),
            )),
            // Only pairs can be predicates.
            Value::List(items) => Value::List(Arc::new(
                (items.iter())
                    .map(|item| match item {
                        Value::Tuple(_) => self.name_key_predicates(item, key),
                        item => item.clone(),
                    })
                    .collect(),
            )),
            Value::Tuple(pair) if pair.len() == 2 => {
                let (k, v) = entry(&pair[0], &pair[1]);
                Value::tuple([k, v])
            }
            other => other.clone(),
        }
    }

    /// Parses predicates on a field: `[greater_than: 1, not: [eq: 3]]`, or a value to be equal to.
    fn parse_predicates(&self, field: &RefField, value: &Value) -> Result<Expr> {
        let (mut entries, at_path) = match value {
            // An empty map asks for a truthy field, an empty list for nothing.
            Value::Map(map) if map.is_empty() => {
                (vec![(Value::atom("eq"), Value::Bool(true))], None)
            }
            Value::Map(map) => {
                let at_path = map.get_name("at_path").and_then(Value::as_list);
                (map.iter().map(|(k, v)| (k.clone(), v.clone())).collect(), at_path)
            }
            Value::Keyword(keyword) => (
                keyword.iter().map(|(k, v)| (Value::Atom(*k), v.clone())).collect(),
                keyword.get_list("at_path"),
            ),
            Value::List(items) => {
                let entries = items.iter().map(|item| match item.as_tuple() {
                    Some([key @ Value::Atom(_), value]) => Some((key.clone(), value.clone())),
                    _ => None,
                });
                match entries.collect::<Option<Vec<_>>>() {
                    Some(entries) => (entries, None),
                    None => (vec![(Value::atom("eq"), value.clone())], None),
                }
            }
            value => (vec![(Value::atom("eq"), value.clone())], None),
        };
        if at_path.is_some() {
            entries.retain(|(key, _)| key.as_text() != Some("at_path"));
        }
        entries.iter().try_fold(true.into(), |expr, (key, value)| {
            Ok(and(expr, self.parse_predicate(field, at_path, key, value)?))
        })
    }
    fn parse_predicate(
        &self,
        field: &RefField,
        at_path: Option<&[Value]>,
        key: &Value,
        value: &Value,
    ) -> Result<Expr> {
        let name = key.as_text().unwrap_or_default();
        if name == "not" {
            let nested = nested_at_path(value, at_path);
            let predicates = with_stack(|| self.parse_predicates(field, &nested))?;
            return Ok(match predicates {
                Expr::Value(_) => negate(predicates),
                predicates => predicates.not(),
            });
        }
        let operator = operator(name);
        let func = if operator.is_none() { self.predicate_function(name) } else { None };
        if operator.is_none() && func.is_none() {
            return Err(AshError::new(ErrorKind::NoSuchFilterPredicate)
                .with("key", key)
                .with("resource", self.resource));
        }
        let reference = Expr::reference(Ref {
            resource: self.resource,
            input: self.public(),
            ..Ref::new(field.clone(), vec![])
        });
        let left = match at_path {
            None => reference,
            Some(path) => {
                Expr::call("get_path", vec![reference, Value::list(path.iter().cloned()).into()])
            }
        };
        let build = || -> Result<Expr> {
            let left = move_expr_to_relationship_path(&self.hydrate(&left)?, &self.path);
            let right = move_expr_to_relationship_path(&self.hydrate(&lift(value))?, &self.path);
            let call = Expr::Call(Arc::new(Call {
                name: Atom::new(name),
                args: vec![left.clone(), right.clone()],
                relationship_path: vec![],
                operator: operator.is_some(),
                named: None,
            }));
            validate_refs(&list_refs(&call, false, false), self.root, &call)?;
            match (operator, func) {
                (Some(operator), _) => self.finish_operator(operator.build(left, right)?),
                (_, Some(func)) => match function::build(func, vec![left, right])? {
                    Expr::Function(built) => self.finish_function(&built),
                    built => Ok(built),
                },
                (None, None) => unreachable!("checked above"),
            }
        };
        build().map_err(|error| match error.kind() {
            ErrorKind::UnknownError => invalid_value(value, error.message_text()),
            _ => error,
        })
    }
}

/// The items of a map whose keys are indexes, in order.
fn indexed(map: &Map) -> Option<Vec<&Value>> {
    let mut items = map
        .iter()
        .map(|(key, value)| match key {
            Value::Int(index) => Some((*index, value)),
            Value::Str(text) => text.parse::<i128>().ok().map(|index| (index, value)),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    items.sort_by_key(|(index, _)| *index);
    Some(items.into_iter().map(|(_, value)| value).collect())
}
/// Splits `%{input: %{separator: " "}, eq: "a b"}` into the arguments and the statement.
fn take_input(value: &Value) -> (Value, Value) {
    match value {
        Value::Map(map) if map.has_name("input") => {
            let mut rest = (**map).clone();
            let input = rest.remove_name("input").unwrap_or(Value::Nil);
            (input, Value::map(rest))
        }
        value => (Value::Nil, value.clone()),
    }
}
/// The predicates under `not` apply at the same path, and a path of their own continues from it.
fn nested_at_path(value: &Value, at_path: Option<&[Value]>) -> Value {
    let Some(at_path) = at_path else { return value.clone() };
    let continued = |inner: Option<&Value>| {
        let mut path = at_path.to_vec();
        path.extend(inner.cloned().unwrap_or(Value::Nil).wrap_list());
        Value::List(Arc::new(path))
    };
    match value {
        Value::Map(map) => {
            let mut map = (**map).clone();
            let inner = map.remove_name("at_path");
            Value::map(map.with("at_path", continued(inner.as_ref())))
        }
        Value::Keyword(keyword) if !keyword.is_empty() => {
            let inner = keyword.get("at_path");
            (**keyword).clone().with("at_path", continued(inner)).into()
        }
        value => Keyword::new().with("eq", value.clone()).with("at_path", continued(None)).into(),
    }
}
