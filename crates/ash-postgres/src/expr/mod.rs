//! Translating expressions to SQL.
//!
//! Whatever has no counterpart with the same meaning is refused with a reason. Nothing is ever left
//! out, because policies are filters.
//!
//! An expression in Ash is `nil` when an operand of a comparison is, like in SQL. Its `and` and `or`
//! are evaluated from left to right, though, so that `nil and false` is `nil`, and `nil or false` is
//! `false`. That makes a difference inside of `not`, and for values, which is why expressions are
//! translated in two ways: *exactly*, or, where only a match counts, so that `NULL` and `FALSE` can
//! stand for each other. The latter gives simple SQL that can use indexes.

mod fragment;
mod functions;
mod literal;
mod operators;
mod related;
#[cfg(test)]
mod tests;

pub(crate) use fragment::{Computed, compute, compute_calculation, uses_sql};
pub(crate) use related::{Loads, Wanted, can_filter_by, can_join, load_aggregates};

use crate::order::Order;
use crate::param::Param;
use crate::transaction::MAX_PARAMS;
use crate::types::{SqlType, quote};
use ash::data_layer::memory::Reader;
use ash::expr::function::Evaluated;
use ash::expr::{BoolOp, EvalOpts, Ref, RefField, TemplateOpts, fill_template};
use ash::filter::{HydrateContext, hydrate_refs};
use ash::query::QueryCalculation;
use ash::resource::Attribute;
use ash::sort::Sort;
use ash::types::{self, StorageStability, StorageType};
use ash::{Expr, Filter, Keyword, Resource, TypeRef, Value};
use related::{Row, Scope, Unknown};

/// The result, or why there is none.
pub(crate) type Translated<T> = Result<T, String>;

/// The name of the table of the resource in every statement.
pub(crate) const ALIAS: &str = "t0";
/// Something that grows further than this is not a sensible statement.
const MAX_LENGTH: usize = 16 * 1024 * 1024;
/// How often calculations, and the filters of relationships, can use others.
const MAX_DEPTH: usize = 100;
/// PostgreSQL has no memory left for statements that nest much deeper.
const MAX_NESTING: usize = 1000;

/// An expression in SQL.
#[derive(Clone, Debug)]
struct Sql {
    text: String,
    type_: SqlType,
    /// The type in Ash, when it is known. Values are compared with the expression in the form that
    /// this type stores them in.
    ash_type: Option<(TypeRef, Keyword)>,
    /// Whether it can be `NULL`.
    nullable: bool,
    /// Whether it can end the statement with an error.
    can_fail: bool,
    false_text: FalseText,
    /// Whether some of its values are plain texts although it is a `:ci_string`, as the results of
    /// `if(flag, ci, text)` are. Ash compares these with case, which SQL does not know any more.
    mixed_case: bool,
}
/// Whether a text can stand for the atom `false`, which is not true. The string `"false"` is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum FalseText {
    String,
    Atom,
    /// It can be both.
    Unclear,
}
impl Sql {
    fn new(text: String, type_: SqlType) -> Self {
        Sql {
            text,
            type_,
            ash_type: None,
            nullable: true,
            can_fail: false,
            false_text: FalseText::String,
            mixed_case: false,
        }
    }
    fn bool(text: String) -> Self {
        Sql::new(text, SqlType::Bool)
    }
    fn not_null(mut self) -> Self {
        self.nullable = false;
        self
    }
    fn can_fail(mut self, can_fail: bool) -> Self {
        self.can_fail = can_fail;
        self
    }
    /// The same value as another type, which must be able to hold it.
    fn cast(self, type_: SqlType) -> Self {
        let text = format!("({})::{}", self.text, type_.name());
        Sql { text, type_, ash_type: None, ..self }
    }
    /// A stored value of a type in Ash.
    fn stored_as(self, (type_, constraints): (TypeRef, Keyword)) -> Self {
        let false_text = if self.type_.is_text() {
            FalseText::of(&type_, &constraints)
        } else {
            FalseText::String
        };
        Sql { ash_type: Some((type_, constraints)), false_text, ..self }
    }
}
impl FalseText {
    /// What it is for the values that a type stores as texts.
    fn of(type_: &TypeRef, constraints: &Keyword) -> Self {
        match types::cast_stored(type_, Value::from("false"), constraints) {
            Ok(Value::Bool(false)) => FalseText::Atom,
            _ => FalseText::String,
        }
    }
}
/// A part of an expression. Values are converted to the type of what they are used with.
#[derive(Clone, Debug)]
enum Operand {
    Value(Value),
    Sql(Sql),
}
impl From<Sql> for Operand {
    fn from(sql: Sql) -> Self {
        Operand::Sql(sql)
    }
}

/// Translates expressions of a resource, and collects the parameters.
pub(crate) struct Translator<'a> {
    resource: Resource,
    params: &'a mut Vec<Param>,
    /// Who the statement runs for, which decides about the related records that there are.
    reader: Option<Reader>,
    /// What names are looked up in: the last one, or the ones before it inside of `parent(..)`.
    scopes: Vec<Scope>,
    /// Whether `upsert_conflict(..)` has a meaning.
    upserts: bool,
    depth: usize,
    /// The number of tables that were joined.
    tables: usize,
    /// The conditions for Ash to know the values that the expression uses. It does not know what is at
    /// a path into something that is neither a map nor a list, not even whether it is `nil`. Then the
    /// record does not match, whatever else the filter says.
    known: Vec<Sql>,
}
impl<'a> Translator<'a> {
    pub fn new(resource: Resource, params: &'a mut Vec<Param>) -> Self {
        Translator::with_scope(Scope::new(Row::new(resource, format!("{ALIAS}."))), params)
    }
    /// For the condition of an index, where a table has no name.
    pub fn for_index(resource: Resource, params: &'a mut Vec<Param>) -> Self {
        Translator::with_scope(Scope::of_index(Row::new(resource, String::new())), params)
    }
    /// For the `DO UPDATE` part of an upsert.
    pub fn for_upsert(resource: Resource, params: &'a mut Vec<Param>) -> Self {
        Translator { upserts: true, ..Translator::new(resource, params) }
    }
    fn with_scope(scope: Scope, params: &'a mut Vec<Param>) -> Self {
        Translator {
            resource: scope.row.resource,
            params,
            reader: None,
            scopes: vec![scope],
            upserts: false,
            depth: 0,
            tables: 0,
            known: vec![],
        }
    }
    /// Says who the statement runs for. Without that, expressions about related records are refused,
    /// because their tenant is not known, nor what the filter of the relationship says for the actor.
    pub fn for_reader(mut self, reader: Reader) -> Self {
        self.reader = Some(reader);
        self
    }

    /// The condition for the records that a filter matches, and whether evaluating it can fail.
    pub fn filter(&mut self, filter: &Filter) -> Translated<Option<(String, bool)>> {
        let Some(expr) = filter.expression.as_ref().filter(|expr| !expr.is_true()) else {
            return Ok(None);
        };
        let sql = all(self.matches(expr)?);
        check_nesting(&sql.text)?;
        Ok(Some((sql.text, sql.can_fail)))
    }
    /// The `ORDER BY` for a sort, and whether evaluating it can fail.
    pub fn sort(&mut self, sort: &Sort) -> Translated<(Order, bool)> {
        let mut can_fail = false;
        let mut items = vec![];
        for item in sort {
            let reference = Ref::new(item.field.clone(), vec![]);
            let sql = match self.value(Unknown::IsNil, |t| t.reference(&reference, true))? {
                Operand::Sql(sql) => sql,
                // Every record has the same value.
                Operand::Value(_) => continue,
            };
            if !sql.type_.is_ordered() {
                return Err(format!("`{}` can not be sorted by", reference.name()));
            }
            check_case(&sql)?;
            check_nesting(&sql.text)?;
            can_fail |= sql.can_fail;
            let direction = if item.order.is_ascending() { "ASC" } else { "DESC" };
            let nils = if item.order.nils_first() { "FIRST" } else { "LAST" };
            items.push((sql.text, format!("{direction} NULLS {nils}")));
        }
        Ok((Order(items), can_fail))
    }
    /// The new value of an attribute that an update sets to an expression.
    pub fn assignment(&mut self, attribute: &Attribute, expr: &Expr) -> Translated<String> {
        let target = column_type(attribute)?;
        let sql = match self.value(Unknown::IsRefused, |t| t.operand(expr, true))? {
            Operand::Value(value) => {
                let (type_, constraints) = (&attribute.type_, &attribute.constraints);
                let value = types::cast_input(type_, value, constraints)
                    .and_then(|value| types::dump_to_native(type_, value, constraints))
                    .map_err(|_| format!("the value for `{}` is invalid", attribute.name))?;
                return Ok(self.bind(&value, &target)?.text);
            }
            Operand::Sql(sql) => sql,
        };
        check_nesting(&sql.text)?;
        let sql = match sql.type_ {
            SqlType::Unknown => {
                self.known_as(sql, attribute.type_.clone(), attribute.constraints.clone())?
            }
            _ => sql,
        };
        let is_same_type =
            sql.ash_type.as_ref().is_some_and(|(type_, _)| *type_ == attribute.type_);
        if is_same_type && sql.type_ == target {
            return Ok(sql.text);
        }
        // Other types can make something else out of a value when they cast it.
        let name = attribute.type_.name();
        let is_kept = match name.strip_prefix("Ash.Type.").unwrap_or_default() {
            "Integer" => sql.type_.is_integer(),
            "Float" => sql.type_.is_integer() || sql.type_ == SqlType::Float,
            "Decimal" => sql.type_.is_number(),
            "String" | "CiString" => sql.type_.is_text(),
            "Boolean" | "Date" | "Duration" | "NaiveDatetime" | "DateTime" | "UtcDatetime"
            | "UtcDatetimeUsec" => sql.type_ == target,
            _ => false,
        };
        if !is_kept {
            return Err(format!("a {} for `{}`", sql.type_.name(), attribute.name));
        }
        Ok(match types::storage_type(&attribute.type_, &attribute.constraints) {
            StorageType::UtcDatetime | StorageType::NaiveDatetime => {
                format!("date_trunc('second', {})", sql.text)
            }
            _ if sql.type_ == target => sql.text,
            _ if sql.type_ == SqlType::Float => self.to_decimal(sql).text,
            _ => sql.cast(target).text,
        })
    }

    fn push(&mut self, param: Param) -> String {
        self.params.push(param);
        format!("${}", self.params.len())
    }
    /// A value as a parameter.
    fn bind(&mut self, value: &Value, type_: &SqlType) -> Translated<Sql> {
        let param = Param::new(value, type_)?;
        if param.is_null() {
            return Ok(Sql::new(format!("NULL::{}", type_.name()), type_.clone()));
        }
        let mut text = self.push(param);
        if type_.is_ci() {
            text = format!("{text}::{}", type_.name());
        }
        Ok(Sql::new(text, type_.clone()).not_null())
    }

    // ------------------------------------------------------------------------------ Conditions

    /// A condition. Unless it is `exact`, `NULL` stands for `FALSE` or the other way around.
    fn condition(&mut self, expr: &Expr, exact: bool) -> Translated<Sql> {
        stacker::maybe_grow(256 * 1024, 4 * 1024 * 1024, || {
            let sql = match expr {
                Expr::Bool(op, ..) => self.chain(*op, &expr.operands(*op), exact, false)?,
                Expr::Not(inner) => {
                    let inner = self.condition(inner, true)?;
                    let text = format!("(NOT {})", inner.text);
                    Sql { nullable: inner.nullable, ..Sql::bool(text) }.can_fail(inner.can_fail)
                }
                Expr::Custom(custom) => self.condition(&custom.expression, exact)?,
                Expr::Function(call) if call.func.name() == "if" && call.args.len() > 1 => {
                    self.choice(&call.args, exact)?
                }
                expr => truth(self.operand(expr, exact)?, exact)?,
            };
            self.within_limits(sql)
        })
    }
    /// `if`, when only the truth of its branches matters. So they can have different types.
    fn choice(&mut self, args: &[Expr], exact: bool) -> Translated<Sql> {
        let nil = Expr::Value(Value::Nil);
        let condition = self.condition(&args[0], false)?;
        let when_true = self.only_if(&condition, true, |t| t.condition(&args[1], exact))?;
        let when_false = args.get(2).unwrap_or(&nil);
        let when_false = self.only_if(&condition, false, |t| t.condition(when_false, exact))?;
        let text = format!(
            "(CASE WHEN {} THEN {} ELSE {} END)",
            condition.text, when_true.text, when_false.text
        );
        let nullable = when_true.nullable || when_false.nullable;
        let can_fail = condition.can_fail || when_true.can_fail || when_false.can_fail;
        Ok(Sql { nullable, can_fail, ..Sql::bool(text) })
    }
    /// Translates something that is only evaluated when a condition is true, or when it is not.
    fn only_if<T>(
        &mut self,
        condition: &Sql,
        is_true: bool,
        translate: impl FnOnce(&mut Self) -> Translated<T>,
    ) -> Translated<T> {
        let known = self.known.len();
        let translated = translate(self)?;
        self.known_only_if(known, condition, is_true);
        Ok(translated)
    }
    /// The same for what was translated since there were `start` conditions for values to be known.
    fn known_only_if(&mut self, start: usize, condition: &Sql, is_true: bool) {
        let known = self.known.split_off(start);
        if known.is_empty() {
            return;
        }
        let known = all(known);
        let text = match is_true {
            true => format!("(CASE WHEN {} THEN {} ELSE TRUE END)", condition.text, known.text),
            false => format!("(CASE WHEN {} THEN TRUE ELSE {} END)", condition.text, known.text),
        };
        let can_fail = condition.can_fail || known.can_fail;
        self.known.push(Sql::bool(text).not_null().can_fail(can_fail));
    }
    /// The first operand of `or` that is true is its result, as it is. That makes a difference when
    /// the result is used as a value.
    fn chain(
        &mut self,
        op: BoolOp,
        operands: &[&Expr],
        exact: bool,
        as_value: bool,
    ) -> Translated<Sql> {
        let last = operands.len() - 1;
        let mut conditions = Vec::with_capacity(operands.len());
        for (index, operand) in operands.iter().enumerate() {
            // Only the last operand of `or` decides whether the result is `nil`.
            let exact = exact && (op == BoolOp::And || index == last);
            let known = self.known.len();
            let condition = if !as_value || op == BoolOp::And || index == last {
                self.condition(operand, exact)?
            } else {
                let operand = self.operand(operand, exact)?;
                match &operand {
                    Operand::Sql(sql) if sql.type_ != SqlType::Bool => {
                        return Err(format!("the value of `or` with a {}", sql.type_.name()));
                    }
                    Operand::Value(value) if !matches!(value, Value::Nil | Value::Bool(_)) => {
                        return Err(format!("the value of `or` with a {}", value.kind()));
                    }
                    _ => truth(operand, exact)?,
                }
            };
            if index > 0 && self.known.len() > known {
                // The operands before this one can decide the result on their own.
                let before = match op {
                    BoolOp::And => all(conditions.clone()),
                    BoolOp::Or => any(conditions.clone(), false),
                };
                self.known_only_if(known, &before, op == BoolOp::And);
            }
            conditions.push(condition);
        }
        Ok(match (op, exact) {
            (BoolOp::And, false) => all(conditions),
            (BoolOp::And, true) => all_exactly(&conditions),
            (BoolOp::Or, exact) => any(conditions, exact),
        })
    }

    // ------------------------------------------------------------------------------ Expressions

    /// An expression. When it is a condition, `exact` applies as in [`Translator::condition`].
    fn operand(&mut self, expr: &Expr, exact: bool) -> Translated<Operand> {
        stacker::maybe_grow(256 * 1024, 4 * 1024 * 1024, || {
            Ok(match self.translate(expr, exact)? {
                Operand::Sql(sql) => Operand::Sql(self.within_limits(sql)?),
                value => value,
            })
        })
    }
    fn translate(&mut self, expr: &Expr, exact: bool) -> Translated<Operand> {
        if let Some(value) = constant(expr)? {
            return Ok(Operand::Value(value));
        }
        match expr {
            Expr::Value(Value::Expr(expr)) => self.operand(expr, exact),
            Expr::Value(value) => Ok(Operand::Value(value.clone())),
            Expr::Ref(reference) => self.reference(reference, exact),
            Expr::Bool(op, ..) => {
                self.chain(*op, &expr.operands(*op), exact, true).map(Operand::Sql)
            }
            Expr::Not(_) => self.condition(expr, exact).map(Operand::Sql),
            Expr::Op(op) => self.operator(op, exact),
            Expr::Function(call) => self.function(call, exact),
            Expr::Custom(custom) => self.operand(&custom.expression, exact),
            Expr::UpsertConflict(field) => self.conflicting(field),
            Expr::List(items) => {
                let items = self.operands(items)?;
                let items = self.same_type(items)?;
                let type_ = match items.first() {
                    Some(Sql { type_: SqlType::Array(_) | SqlType::Json, .. }) | None => {
                        return Err("a list that is not of plain values".into());
                    }
                    Some(item) => SqlType::Array(Box::new(item.type_.clone())),
                };
                let can_fail = items.iter().any(|item| item.can_fail);
                let mixed_case = items.iter().any(|item| item.mixed_case);
                let texts: Vec<String> = items.into_iter().map(|item| item.text).collect();
                let text = format!("ARRAY[{}]::{}", texts.join(", "), type_.name());
                let list = Sql::new(text, type_).not_null().can_fail(can_fail);
                Ok(Sql { mixed_case, ..list }.into())
            }
            Expr::Exists(exists) => self.exists(exists).map(Operand::Sql),
            Expr::Parent(inner) => self.in_parent(|t| t.operand(inner, exact)),
            Expr::Map(_) | Expr::Tuple(_) => Err("a map or tuple of expressions".into()),
            Expr::Template(template) => Err(format!("{template:?}, which has no value yet")),
            Expr::Call(call) => Err(format!("`{}`, which is not resolved", call.name)),
        }
    }
    fn operands(&mut self, exprs: &[Expr]) -> Translated<Vec<Operand>> {
        exprs.iter().map(|expr| self.operand(expr, true)).collect()
    }

    fn reference(&mut self, reference: &Ref, exact: bool) -> Translated<Operand> {
        let sql = match self.any_reference(reference, exact)? {
            Operand::Sql(sql) => sql,
            value => return Ok(value),
        };
        if let Some((type_, constraints)) = &sql.ash_type
            && types::storage_stability(type_, constraints) != StorageStability::Stable
        {
            return Err(format!("`{}`, whose stored value changes", reference.name()));
        }
        Ok(sql.into())
    }
    /// A reference that may have a type whose stored values can not be compared.
    fn any_reference(&mut self, reference: &Ref, exact: bool) -> Translated<Operand> {
        if reference.combinations {
            return Err("a field of a combination".into());
        }
        let path = &reference.relationship_path;
        let row = self.row(path)?;
        match &reference.field {
            RefField::Name(name) => match row.resource.attribute(*name) {
                Some(attribute) => Ok(column(&row.prefix, attribute)?.into()),
                None => Err(format!("`{name}`, which is not an attribute")),
            },
            RefField::Attribute(attribute) => Ok(column(&row.prefix, row.own(attribute)?)?.into()),
            RefField::Calculation(calculation) => {
                let known = self.known.len();
                let value = self.at_one(path, |t| t.calculation(calculation, &row, exact))?;
                let Some(exists) = row.exists.filter(|_| !path.is_empty()) else {
                    return Ok(value);
                };
                self.known_only_if(known, &Sql::bool(exists.clone()), true);
                self.only_when(&exists, value)
            }
            RefField::Aggregate(aggregate) => {
                let value = self.at_one(path, |t| t.aggregate(aggregate, &row))?;
                match row.exists.filter(|_| !path.is_empty()) {
                    Some(exists) => self.default_unless(&exists, value, aggregate),
                    None => Ok(value.into()),
                }
            }
        }
    }
    /// A value that is `nil` unless a condition holds.
    fn only_when(&mut self, condition: &str, value: Operand) -> Translated<Operand> {
        let sql = match value {
            Operand::Value(Value::Nil) => return Ok(value),
            Operand::Value(_) => self.same_type(vec![value])?.remove(0),
            Operand::Sql(sql) => sql,
        };
        let text = format!("(CASE WHEN {condition} THEN {} END)", sql.text);
        Ok(Sql { text, nullable: true, ..sql }.into())
    }
    fn conflicting(&mut self, field: &RefField) -> Translated<Operand> {
        if !self.upserts {
            return Err("`upsert_conflict` outside of an upsert".into());
        }
        match self.resource.attribute(field.name()) {
            Some(attribute) => Ok(column("EXCLUDED.", attribute)?.into()),
            None => Err(format!("`upsert_conflict({})`, which is not an attribute", field.name())),
        }
    }
    /// The expression of a calculation of a row in its place.
    fn calculation(
        &mut self,
        calculation: &QueryCalculation,
        row: &Row,
        exact: bool,
    ) -> Translated<Operand> {
        let name = RefField::Calculation(calculation.clone().into()).name();
        // Only the calculations in a query know who they run for. The ones in the filter and the
        // values of a changeset, and the ones that these use, do not.
        let mut calculation = calculation.clone();
        if let Some(reader) = &self.reader {
            let base = &mut calculation.context.base;
            base.actor = base.actor.take().or_else(|| reader.actor.clone());
            base.tenant = base.tenant.take().or_else(|| reader.tenant.clone());
        }
        let expr = calculation
            .expression()
            .ok_or_else(|| format!("the calculation `{name}`, which has no expression"))?;
        let parents = self.parents();
        let expr = resolve(&calculation, &expr, row.resource, &parents)
            .map_err(|error| format!("the calculation `{name}`: {}", error.message_text()))?;
        let type_ = calculation.type_.clone().map(|type_| (type_, calculation.constraints.clone()));
        match (self.deeper(&name, |t| t.operand(&expr, exact))?, type_) {
            (Operand::Sql(sql), Some((type_, constraints))) if sql.type_ == SqlType::Unknown => {
                self.known_as(sql, type_, constraints).map(Operand::Sql)
            }
            (operand, _) => Ok(operand),
        }
    }
    /// Translates what something with this name consists of. That can never end, when it uses itself.
    fn deeper<T>(
        &mut self,
        name: &str,
        translate: impl FnOnce(&mut Self) -> Translated<T>,
    ) -> Translated<T> {
        if self.depth == MAX_DEPTH {
            return Err(format!("`{name}`, which never ends"));
        }
        self.depth += 1;
        let translated = translate(self);
        self.depth -= 1;
        translated
    }

    fn within_limits(&self, sql: Sql) -> Translated<Sql> {
        if sql.text.len() > MAX_LENGTH {
            return Err("an expression of this size".into());
        }
        if self.params.len() > MAX_PARAMS {
            return Err(format!("more than {MAX_PARAMS} values in a statement"));
        }
        Ok(sql)
    }
}

/// Fills in who a calculation runs for, resolves its names, and hides what the actor may not see.
fn resolve(
    calculation: &QueryCalculation,
    expr: &Expr,
    resource: Resource,
    parents: &[Resource],
) -> ash::Result<Expr> {
    let context = &calculation.context;
    let expr = fill_template(
        expr,
        &TemplateOpts {
            actor: context.actor.as_ref(),
            tenant: context.tenant.as_ref(),
            args: Some(&context.arguments),
            context: Some(&context.source_context),
            ..Default::default()
        },
    )?;
    let hydrate = HydrateContext {
        source_context: Some(context.source_context.clone()),
        ..HydrateContext::new(resource).with_parent_stack(parents.to_vec())
    };
    let expr = hydrate_refs(&expr, &hydrate)?;
    let authorize = ash::actions::read::related_authorization::authorize_calculation;
    Ok(authorize(calculation.clone(), expr, resource, parents, context.domain)?.1)
}

/// The value of an expression that does not depend on a record.
fn constant(expr: &Expr) -> Translated<Option<Value>> {
    match expr {
        Expr::Value(Value::Expr(_)) => return Ok(None),
        Expr::Value(value) => return Ok(Some(value.clone())),
        _ => {}
    }
    let depends = |expr: &Expr| match expr {
        Expr::Function(call) => {
            matches!(call.func.name().as_str(), "error" | "required!") || fragment::is_text(call)
        }
        expr => matches!(
            expr,
            Expr::Ref(_)
                | Expr::UpsertConflict(_)
                | Expr::Exists(_)
                | Expr::Parent(_)
                | Expr::Template(_)
                | Expr::Custom(_)
                | Expr::Call(_)
        ),
    };
    if expr.any(&mut |expr| depends(expr)) {
        return Ok(None);
    }
    let opts = EvalOpts { unknown_on_unknown_refs: true, ..Default::default() };
    match ash::expr::eval_hydrated(expr, &opts).map_err(|error| error.message_text())? {
        Evaluated::Known(value) => Ok(Some(value)),
        Evaluated::Unknown => Err("an expression whose value is not known".into()),
    }
}

fn column_type(attribute: &Attribute) -> Translated<SqlType> {
    SqlType::of(attribute)
        .ok_or_else(|| format!("`{}` of the type {:?}", attribute.name, attribute.type_))
}
/// The column of an attribute in the table of a statement.
pub(crate) fn attribute_column(attribute: &Attribute) -> Translated<String> {
    Ok(column(&format!("{ALIAS}."), attribute)?.text)
}
fn column(prefix: &str, attribute: &Attribute) -> Translated<Sql> {
    let type_ = column_type(attribute)?;
    let mut text = format!("{prefix}{}", quote(&attribute.source));
    if type_ == SqlType::Json {
        // Others can write the `null` of JSON, which is `nil` as well.
        text = format!("NULLIF({text}::jsonb, 'null'::jsonb)");
    } else if type_.is_ci() {
        // The column can be a plain text, which would be compared with case. For a column that has the
        // type already, the cast means nothing.
        text.push_str(&format!("::{}", type_.name()));
    }
    // The table may allow `NULL` where the resource does not.
    let sql = Sql::new(text, type_);
    Ok(sql.stored_as((attribute.type_.clone(), attribute.constraints.clone())))
}
/// Refuses a text whose case only matters for some of its values, where the result depends on that.
fn check_case(sql: &Sql) -> Translated<()> {
    match sql.mixed_case {
        true => Err("a value that can be a :ci_string or another text".into()),
        false => Ok(()),
    }
}
/// Whether the statement nests too deeply for PostgreSQL, which says that it has no memory left.
fn check_nesting(text: &str) -> Translated<()> {
    let (mut depth, mut deepest, mut quoted) = (0usize, 0, false);
    for byte in text.bytes() {
        match byte {
            b'"' => quoted = !quoted,
            b'(' if !quoted => {
                depth += 1;
                deepest = deepest.max(depth);
            }
            b')' if !quoted => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    match deepest > MAX_NESTING {
        true => Err(format!("an expression that nests more than {MAX_NESTING} levels")),
        false => Ok(()),
    }
}

/// Everything except for `nil` and `false` is true.
fn truth(operand: Operand, exact: bool) -> Translated<Sql> {
    let sql = match operand {
        Operand::Value(Value::Nil) => return Ok(Sql::bool("NULL::boolean".into())),
        Operand::Value(value) => {
            let text = if value.is_truthy() { "TRUE" } else { "FALSE" };
            return Ok(Sql::bool(text.into()).not_null());
        }
        Operand::Sql(sql) => sql,
    };
    let text = match (&sql.type_, sql.false_text) {
        (SqlType::Bool, _) => return Ok(sql),
        (SqlType::Unknown, _) => return Ok(sql.cast(SqlType::Bool)),
        (SqlType::Json, _) => format!("({} <> 'false'::jsonb)", sql.text),
        (SqlType::Text | SqlType::CiText, FalseText::Atom) => {
            format!("({}::text <> 'false')", sql.text)
        }
        (SqlType::Text | SqlType::CiText, FalseText::Unclear) => {
            return Err("a condition that can be a text or the atom `false`".into());
        }
        _ if exact => format!("(CASE WHEN {} IS NOT NULL THEN TRUE END)", sql.text),
        _ => {
            let text = format!("({} IS NOT NULL)", sql.text);
            return Ok(Sql::bool(text).not_null().can_fail(sql.can_fail));
        }
    };
    Ok(Sql { nullable: sql.nullable, ..Sql::bool(text) }.can_fail(sql.can_fail))
}
fn join(conditions: &[Sql], operator: &str) -> String {
    match conditions {
        [] => "TRUE".to_owned(),
        [condition] => condition.text.clone(),
        conditions => {
            let texts: Vec<&str> = conditions.iter().map(|c| c.text.as_str()).collect();
            format!("({})", texts.join(operator))
        }
    }
}
/// Conditions that all have to match. PostgreSQL evaluates them in any order, so the ones that can
/// fail are guarded by the others.
fn all(conditions: Vec<Sql>) -> Sql {
    let nullable = conditions.iter().any(|condition| condition.nullable);
    let (failing, safe): (Vec<Sql>, Vec<Sql>) = conditions.into_iter().partition(|c| c.can_fail);
    let Some(guarded) =
        failing.into_iter().rev().map(|condition| condition.text).reduce(|rest, condition| {
            format!("(CASE WHEN {condition} THEN {rest} ELSE FALSE END)")
        })
    else {
        return Sql { nullable, ..Sql::bool(join(&safe, " AND ")) };
    };
    let text = match safe.is_empty() {
        true => guarded,
        // Outside of the `CASE`, the safe conditions can use indexes.
        false => {
            let safe = join(&safe, " AND ");
            format!("({safe} AND (CASE WHEN {safe} THEN {guarded} ELSE FALSE END))")
        }
    };
    Sql { nullable, can_fail: true, ..Sql::bool(text) }
}
/// The first condition that is not true decides whether the result is `NULL` or `FALSE`. This is
/// split in the middle, so that long chains do not nest deeply.
fn all_exactly(conditions: &[Sql]) -> Sql {
    let nullable = conditions.iter().any(|condition| condition.nullable);
    let can_fail = conditions.iter().any(|condition| condition.can_fail);
    let (last, first) = match conditions.split_last() {
        Some((only, [])) => return only.clone(),
        Some(split) => split,
        None => return Sql::bool("TRUE".into()).not_null(),
    };
    if !can_fail && first.iter().all(|condition| !condition.nullable) {
        return Sql { nullable: last.nullable, ..Sql::bool(join(conditions, " AND ")) };
    }
    let (left, right) = conditions.split_at(conditions.len() / 2);
    let (left, right) = (all_exactly(left).text, all_exactly(right).text);
    let text = format!("(CASE {left} WHEN TRUE THEN {right} WHEN FALSE THEN FALSE END)");
    Sql { nullable, can_fail, ..Sql::bool(text) }
}
/// Conditions of which one has to match. When none does, the result is that of the last one.
fn any(conditions: Vec<Sql>, exact: bool) -> Sql {
    let nullable = match exact {
        true => conditions.last().is_some_and(|condition| condition.nullable),
        false => conditions.iter().any(|condition| condition.nullable),
    };
    let can_fail = conditions.iter().any(|condition| condition.can_fail);
    let text = match conditions.split_last() {
        Some((last, first @ [_, ..])) if can_fail || exact => {
            let first: Vec<String> = first
                .iter()
                .map(|condition| format!("WHEN {} THEN TRUE", condition.text))
                .collect();
            format!("(CASE {} ELSE {} END)", first.join(" "), last.text)
        }
        _ => join(&conditions, " OR "),
    };
    Sql { nullable, can_fail, ..Sql::bool(text) }
}
