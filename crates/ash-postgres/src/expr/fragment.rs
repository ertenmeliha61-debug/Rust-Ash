//! `fragment("lower(?)", title)`: a part of an expression that is written in SQL.
//!
//! PostgreSQL knows the type of its result, but nobody else does. So the result has the type of what it is
//! compared with, of the attribute or calculation that it is the value of, or the one that `type(..)` gives it.
//! It is an error when there is none of these, because a wrong guess would change who a policy lets in.

use super::operators::type_of;
use super::related::Unknown;
use super::{Operand, Sql, Translated, Translator, check_nesting};
use crate::param::Param;
use crate::solve::Wanted;
use crate::types::SqlType;
use ash::data_layer::memory::Reader;
use ash::error::Result;
use ash::expr::{FunctionExpr, RefField};
use ash::filter::functions::{Fragment, FragmentPart};
use ash::filter::{HydrateContext, hydrate_refs};
use ash::query::QueryCalculation;
use ash::types;
use ash::{AshError, Domain, Expr, Keyword, Resource, TypeRef, Value};

/// Whether a call of `fragment` has a text, and not a function that is called in memory.
pub(super) fn is_text(call: &FunctionExpr) -> bool {
    call.func.name() == "fragment"
        && call.args.first().and_then(|text| text.as_value()).is_some_and(|v| v.as_str().is_some())
}

/// Whether an expression, or a calculation that it uses, has a part in SQL. Nobody can evaluate it in memory then.
pub(crate) fn uses_sql(expr: &Expr) -> bool {
    expr.any(&mut |expr| match expr {
        Expr::Function(call) => is_text(call),
        Expr::Call(call) => {
            call.name == "fragment"
                && call.args.first().and_then(Expr::as_value).is_some_and(|v| v.as_str().is_some())
        }
        Expr::Value(Value::Expr(inner)) => uses_sql(inner),
        Expr::Ref(reference) => match &reference.field {
            RefField::Calculation(calculation) => {
                stacker::maybe_grow(256 * 1024, 4 * 1024 * 1024, || {
                    calculation.expression().is_some_and(|expr| uses_sql(&expr))
                })
            }
            RefField::Aggregate(aggregate) => {
                let filter = aggregate.query.as_ref().and_then(|query| query.filter.as_ref());
                filter.and_then(|filter| filter.expression.as_ref()).is_some_and(uses_sql)
            }
            _ => false,
        },
        _ => false,
    })
}
/// A value for each record of a statement, or for one that is not stored.
pub(crate) struct Computed {
    pub sql: String,
    /// What it is read as.
    pub type_: SqlType,
    pub can_fail: bool,
    /// Makes the value in Ash of it.
    pub cast: Box<dyn Fn(Value) -> Result<Value> + Send + Sync>,
}
/// Translates an expression whose value is needed in memory.
pub(crate) fn compute(
    resource: Resource,
    params: &mut Vec<Param>,
    expr: &Expr,
    wanted: Wanted,
    reader: Reader,
) -> Translated<Computed> {
    let type_ = match wanted {
        Wanted::Attribute(name) => resource
            .attribute(name)
            .map(|attribute| (attribute.type_.clone(), attribute.constraints.clone())),
        Wanted::Condition | Wanted::Value => None,
    };
    let is_condition = matches!(wanted, Wanted::Condition);
    compute_as(resource, params, expr, type_, is_condition, reader)
}
/// The same for a calculation.
pub(crate) fn compute_calculation(
    resource: Resource,
    params: &mut Vec<Param>,
    calculation: &QueryCalculation,
    expr: &Expr,
    domain: Option<Domain>,
) -> Translated<Computed> {
    let base = &calculation.context.base;
    let reader = Reader {
        domain,
        actor: base.actor.clone(),
        tenant: base.tenant.clone(),
        as_of: base.as_of.clone(),
    };
    let type_ = calculation.type_.clone().map(|type_| (type_, calculation.constraints.clone()));
    compute_as(resource, params, expr, type_, false, reader)
}
fn compute_as(
    resource: Resource,
    params: &mut Vec<Param>,
    expr: &Expr,
    type_: Option<(TypeRef, Keyword)>,
    is_condition: bool,
    reader: Reader,
) -> Translated<Computed> {
    let expr = hydrate_refs(expr, &HydrateContext::new(resource));
    let expr = expr.map_err(|error| error.message_text())?;
    let mut translator = Translator::new(resource, params).for_reader(reader);
    let operand = translator.value(Unknown::IsNil, |t| match is_condition {
        true => t.condition(&expr, true).map(Operand::Sql),
        false => t.operand(&expr, true),
    })?;
    let mut sql = match operand {
        Operand::Value(Value::Nil) => Sql::new("NULL".to_owned(), SqlType::Text),
        value @ Operand::Value(_) => {
            let type_ = type_of(&value)?;
            translator.typed(value, &type_)?
        }
        Operand::Sql(sql) => sql,
    };
    if sql.type_ == SqlType::Unknown {
        let (type_, constraints) = type_.clone().ok_or_else(|| SqlType::Unknown.name())?;
        sql = translator.known_as(sql, type_, constraints)?;
    }
    check_nesting(&sql.text)?;
    let ash_type = sql.ash_type.clone().or(type_);
    let cast = move |value: Value| match &ash_type {
        Some((type_, constraints)) if !value.is_nil() => {
            types::cast_stored(type_, value, constraints).map_err(|error| {
                AshError::unknown(format!(
                    "a fragment of SQL has a value that is not a {type_}: {}",
                    AshError::from(error).message_text()
                ))
            })
        }
        _ => Ok(value),
    };
    // Case insensitive texts are sent as plain ones.
    let text = format!("({})::{}", sql.text, sql.type_.wire_name());
    Ok(Computed { sql: text, type_: sql.type_, can_fail: sql.can_fail, cast: Box::new(cast) })
}

impl Translator<'_> {
    pub(super) fn fragment(&mut self, call: &FunctionExpr) -> Translated<Operand> {
        if !is_text(call) {
            return Err("a `fragment` that is a function, which only works in memory".into());
        }
        let parts = Fragment::parts(call);
        let written: String = parts
            .iter()
            .map(|part| match part {
                FragmentPart::Raw(text) => text.as_str(),
                FragmentPart::Expr(_) => "0",
            })
            .collect();
        check(&written).map_err(|problem| format!("the fragment {written}: {problem}"))?;

        let mut text = String::new();
        for part in parts {
            match part {
                FragmentPart::Raw(raw) => text.push_str(&raw),
                FragmentPart::Expr(expr) => text.push_str(&match self.operand(expr, true)? {
                    Operand::Sql(sql) => sql.text,
                    Operand::Value(Value::Nil) => "NULL".to_owned(),
                    value @ Operand::Value(_) => {
                        let type_ =
                            type_of(&value).map_err(|kind| format!("{kind} in a fragment"))?;
                        self.typed(value, &type_)?.text
                    }
                }),
            }
        }
        // It can do anything, so other conditions are evaluated before it.
        Ok(Sql::new(text, SqlType::Unknown).can_fail(true).into())
    }

    /// Gives a fragment the type of what it is used together with.
    pub(super) fn like(&self, operand: Operand, other: &Operand) -> Operand {
        let Operand::Sql(sql) = operand else { return operand };
        let is_known = sql.type_ != SqlType::Unknown;
        let other = type_of(other).ok().filter(|_| !is_known);
        let type_ = match other {
            // Nothing is rounded: the fragment can have digits after the point.
            Some(SqlType::Int | SqlType::WideInt | SqlType::Decimal) => SqlType::Decimal,
            Some(
                type_ @ (SqlType::Text
                | SqlType::CiText
                | SqlType::Uuid
                | SqlType::Bool
                | SqlType::Float
                | SqlType::Naive
                | SqlType::Utc),
            ) => type_,
            // As a date, a datetime would lose its time. The others have several forms.
            _ => return sql.into(),
        };
        sql.cast(type_).into()
    }
    /// The same for both sides of an operator.
    pub(super) fn alike(&self, left: Operand, right: Operand) -> (Operand, Operand) {
        let left = self.like(left, &right);
        let right = self.like(right, &left);
        (left, right)
    }
}

/// Mistakes that would change what is around the fragment, or that belong to others.
fn check(text: &str) -> std::result::Result<(), &'static str> {
    let (mut depth, mut quote) = (0i64, None);
    let mut chars = text.chars().peekable();
    while let Some(char) = chars.next() {
        match (quote, char) {
            (Some(open), char) => quote = Some(open).filter(|open| *open != char),
            (None, '\'' | '"') => quote = Some(char),
            (None, '(') => depth += 1,
            (None, ')') => {
                depth -= 1;
                // The first and last parentheses are around all of it.
                if depth < 0 || depth == 0 && chars.peek().is_some() {
                    return Err("its parentheses do not match");
                }
            }
            (None, ';') => return Err("it has more than one statement"),
            (None, '$') => return Err("values are written as `?`, and not as `$1`"),
            (None, '-') if chars.peek() == Some(&'-') => return Err("it has a comment"),
            (None, '/') if chars.peek() == Some(&'*') => return Err("it has a comment"),
            _ => {}
        }
    }
    match (quote, depth) {
        (Some(_), _) => Err("a quote is not closed"),
        (None, 0) => Ok(()),
        _ => Err("its parentheses do not match"),
    }
}
