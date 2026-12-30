//! Templates: placeholders such as `^actor(:id)`.

use super::{Expr, Ref, RefField, Template};
use crate::changeset::PrivateContext;
use crate::filter::functions::{anchor_relative_time, is_relative_time_function};
use crate::process::with_stack;
use crate::query::QueryCalculation;
use crate::resource::calculation::builtins::Expression;
use crate::{AsOf, AshError, Atom, Changeset, Keyword, Map, Result, Value, atom};
use chrono::{DateTime, Utc};
use std::sync::Arc;

/// Where the values of templates come from. Templates without a source are left alone when the
/// source is `None`.
#[derive(Clone, Copy, Default)]
pub struct TemplateOpts<'a> {
    pub actor: Option<&'a Value>,
    pub tenant: Option<&'a Value>,
    pub args: Option<&'a Map>,
    pub context: Option<&'a Map>,
    /// Where `context` does not have the keys that Ash sets, such as `accessing_from`.
    pub private: Option<&'a PrivateContext>,
    /// For `atomic_ref`.
    pub changeset: Option<&'a Changeset>,
    /// Replaces `now()` and friends. Defaults to the `as_of` that is shared by the context.
    pub as_of: Option<DateTime<Utc>>,
}
impl TemplateOpts<'_> {
    /// Looks up the `as_of` of the context.
    fn with_shared_as_of(self) -> Self {
        let shared = || {
            let context = self.context?;
            let in_section =
                |name: Atom| context.get_atom(name)?.get_field("as_of")?.clone().into_option();
            let as_of = in_section(atom!("private")).or_else(|| in_section(atom!("shared")))?;
            match AsOf::from(as_of).write_instant() {
                Some(Value::DateTime(instant)) => Some(instant),
                _ => None,
            }
        };
        TemplateOpts { as_of: self.as_of.or_else(shared), ..self }
    }
    /// Whether a node is replaced.
    fn applies_to(&self, expr: &Expr) -> bool {
        match expr {
            Expr::Template(_) => true,
            Expr::Call(call) => {
                self.as_of.is_some() && is_relative_time_function(call.name) && !call.operator
            }
            Expr::Function(call) => {
                self.as_of.is_some() && is_relative_time_function(call.func.name())
            }
            Expr::Value(value) => contains_expr(value),
            _ => false,
        }
    }
}

/// Replaces templates (`Ash.Expr.fill_template/2`). Missing actors, arguments and context values
/// become `nil`.
pub fn fill_template(expr: &Expr, opts: &TemplateOpts<'_>) -> Result<Expr> {
    fill_if_needed(expr, &opts.with_shared_as_of())
}
/// [`fill_template`] that leaves `now()` and the like alone unless `opts` have an `as_of`, for a query
/// whose time may still change.
pub(crate) fn fill_placeholders(expr: &Expr, opts: &TemplateOpts<'_>) -> Result<Expr> {
    fill_if_needed(expr, opts)
}
fn fill_if_needed(expr: &Expr, opts: &TemplateOpts<'_>) -> Result<Expr> {
    if expr.any(&mut |node| opts.applies_to(node)) { fill(expr, opts) } else { Ok(expr.clone()) }
}
/// [`fill_template`] for the expressions inside of a value.
pub fn fill_value_template(value: &Value, opts: &TemplateOpts<'_>) -> Result<Value> {
    if contains_expr(value) {
        fill_value(value, &opts.with_shared_as_of())
    } else {
        Ok(value.clone())
    }
}
fn fill_value(value: &Value, opts: &TemplateOpts<'_>) -> Result<Value> {
    with_stack(|| fill_parts(value, opts))
}
fn fill_parts(value: &Value, opts: &TemplateOpts<'_>) -> Result<Value> {
    let fill = |value: &Value| fill_value(value, opts);
    let fill_all = |values: &[Value]| values.iter().map(fill).collect::<Result<Vec<_>>>();
    Ok(match value {
        Value::Expr(expr) => Value::expr(fill_if_needed(expr, opts)?),
        Value::List(items) => Value::List(fill_all(items)?.into()),
        Value::Tuple(items) => Value::Tuple(fill_all(items)?.into()),
        Value::Map(map) => Value::map(
            map.iter()
                .map(|(key, value)| Ok((fill(key)?, fill(value)?)))
                .collect::<Result<Map>>()?,
        ),
        Value::Keyword(keyword) => Value::keyword(
            keyword
                .iter()
                .map(|(key, value)| Ok((*key, fill(value)?)))
                .collect::<Result<Keyword>>()?,
        ),
        value => value.clone(),
    })
}
/// [`fill_template`] for the expression of an ad hoc calculation.
pub fn fill_calculation_template(
    calculation: &QueryCalculation,
    opts: &TemplateOpts<'_>,
) -> Result<QueryCalculation> {
    let mut calculation = calculation.clone();
    let expression = calculation.module.as_any().and_then(|any| any.downcast_ref::<Expression>());
    if let Some(expression) = expression {
        let expr = fill_template(&expression.expr, opts)?;
        calculation.module = Arc::new(Expression { expr });
    }
    Ok(calculation)
}

fn fill(expr: &Expr, opts: &TemplateOpts<'_>) -> Result<Expr> {
    match expr {
        Expr::Template(template) => fill_placeholder(template, opts),
        Expr::Value(value) => Ok(Expr::value(fill_value(value, opts)?)),
        _ => {
            let mut filled = expr.try_map_children(&mut |child| fill_if_needed(child, opts))?;
            if let Expr::List(_) | Expr::Tuple(_) | Expr::Map(_) = &filled
                && let Some(value) = filled.to_value()
            {
                filled = Expr::Value(value);
            }
            let Some(as_of) = opts.as_of else { return Ok(filled) };
            let anchored = match &filled {
                Expr::Call(call)
                    if !call.operator
                        && call.relationship_path.is_empty()
                        && call.named.is_none() =>
                {
                    anchor_relative_time(call.name, &call.args, as_of)
                }
                Expr::Function(call) => anchor_relative_time(call.func.name(), &call.args, as_of),
                _ => None,
            };
            anchored.unwrap_or(Ok(filled))
        }
    }
}

fn fill_placeholder(template: &Template, opts: &TemplateOpts<'_>) -> Result<Expr> {
    // The values may contain templates themselves.
    let filled = |value: &Value| Ok(Expr::value(fill_value(value, opts)?));
    let unfilled = || Ok(Expr::Template(template.clone()));
    match template {
        Template::Actor(path) => match opts.actor {
            Some(actor) => filled(&actor_value(actor, path)?),
            None => unfilled(),
        },
        Template::Tenant => match opts.tenant {
            Some(tenant) => filled(tenant),
            None => unfilled(),
        },
        Template::Arg(name) => match opts.args {
            Some(args) => filled(args.get_name(*name).unwrap_or(&Value::Nil)),
            None => unfilled(),
        },
        Template::Context(path) => match (opts.context, path.split_first()) {
            (Some(context), Some((key, rest))) => {
                let value = match key.as_atom() {
                    None => context.get(key).cloned(),
                    Some(name) => context
                        .get_name(name)
                        .cloned()
                        .or_else(|| opts.private?.context_value(name.as_str())),
                };
                filled(&value.map_or(Value::Nil, |value| value.get_path(rest)))
            }
            _ => unfilled(),
        },
        Template::AtomicRef(field) => match opts.changeset {
            Some(changeset) => fill_if_needed(&changeset.new_value_ref(*field), opts),
            None => unfilled(),
        },
        Template::Ref { path, name } => {
            let path =
                path.iter().map(|part| fill_if_needed(part, opts)).collect::<Result<Vec<_>>>()?;
            let name = fill_if_needed(name, opts)?;
            let names = path.iter().map(as_name).collect::<Option<Vec<Atom>>>();
            Ok(match (names, as_name(&name)) {
                (Some(path), Some(name)) => Expr::reference(Ref::new(RefField::Name(name), path)),
                _ => Expr::Template(Template::Ref { path, name: Arc::new(name) }),
            })
        }
        Template::Combinations(name) => {
            let reference = Ref::new(RefField::Name(*name), vec![]);
            Ok(Expr::reference(Ref { combinations: true, ..reference }))
        }
        Template::Previous(_) => unfilled(),
    }
}
fn as_name(expr: &Expr) -> Option<Atom> {
    expr.as_value().and_then(Value::as_text).map(Atom::new)
}

fn actor_value(actor: &Value, path: &[Value]) -> Result<Value> {
    if matches!(path, [Value::Atom(key)] if *key == atom!("_primary_key")) {
        return Ok(actor.as_record().map(|record| record.primary_key()).into());
    }
    let value = actor.get_path(path);
    if value.is_not_loaded() {
        return Err(AshError::framework(format!(
            "Actor field is not loaded: {:?}\n\nActor: {actor:?}\n\nEnsure the field is loaded on \
             the actor before using it in a filter template.",
            Value::from(path)
        )));
    }
    Ok(value)
}

/// Whether a value contains an expression, at any depth.
pub(crate) fn contains_expr(value: &Value) -> bool {
    match value {
        Value::Expr(_) => true,
        Value::List(items) | Value::Tuple(items) => items.iter().any(contains_expr),
        Value::Map(map) => map.iter().any(|(k, v)| contains_expr(k) || contains_expr(v)),
        Value::Keyword(keyword) => keyword.iter().any(|(_, v)| contains_expr(v)),
        _ => false,
    }
}
fn value_references(value: &Value, pred: &mut dyn FnMut(&Expr) -> bool) -> bool {
    match value {
        Value::Expr(expr) => template_references(expr, pred),
        Value::List(items) | Value::Tuple(items) => {
            items.iter().any(|item| value_references(item, pred))
        }
        Value::Map(map) => {
            map.iter().any(|(k, v)| value_references(k, pred) || value_references(v, pred))
        }
        Value::Keyword(keyword) => keyword.iter().any(|(_, v)| value_references(v, pred)),
        _ => false,
    }
}
/// Whether any part of an expression, also inside of values, matches
/// (`Ash.Expr.template_references?/2`).
pub fn template_references(expr: &Expr, pred: &mut dyn FnMut(&Expr) -> bool) -> bool {
    expr.any(&mut |node| {
        pred(node) || matches!(node, Expr::Value(value) if value_references(value, pred))
    })
}
fn references(expr: &Expr, pred: fn(&Template) -> bool) -> bool {
    template_references(expr, &mut |node| matches!(node, Expr::Template(t) if pred(t)))
}
pub fn references_actor(expr: &Expr) -> bool {
    references(expr, |template| matches!(template, Template::Actor(_)))
}
pub fn references_argument(expr: &Expr) -> bool {
    references(expr, |template| matches!(template, Template::Arg(_)))
}
pub fn references_context(expr: &Expr) -> bool {
    references(expr, |template| matches!(template, Template::Context(_)))
}
/// Whether an expression depends on the current time, with `now()`, `today()`, `ago(..)` or
/// `from_now(..)`.
pub fn references_relative_time(expr: &Expr) -> bool {
    template_references(expr, &mut |node| match node {
        Expr::Call(call) => !call.operator && is_relative_time_function(call.name),
        Expr::Function(call) => is_relative_time_function(call.func.name()),
        _ => false,
    })
}

/// Whether the result of an expression can be `nil`. When in doubt, it can.
pub fn can_return_nil(expr: &Expr) -> bool {
    match expr {
        Expr::Value(value) => value.is_nil() || matches!(value, Value::Expr(_)),
        Expr::Bool(_, left, right) => with_stack(|| can_return_nil(left) || can_return_nil(right)),
        Expr::Not(expr) | Expr::Parent(expr) => with_stack(|| can_return_nil(expr)),
        Expr::Exists(_) => false,
        Expr::Op(op) => with_stack(|| op.op.can_return_nil(&op.left, &op.right)),
        Expr::Function(call) => with_stack(|| call.func.can_return_nil(&call.args)),
        Expr::Ref(reference) => match &reference.field {
            RefField::Attribute(attribute) => attribute.allow_nil,
            RefField::Calculation(calculation) => calculation.allow_nil,
            RefField::Name(_) | RefField::Aggregate(_) => true,
        },
        other => other.is_expr(),
    }
}
