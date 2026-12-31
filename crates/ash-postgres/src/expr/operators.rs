//! Operators.

use super::literal::{check_equality, equal_values, fitting, is_hash, natural_type};
use super::{FalseText, Operand, Sql, Translated, Translator, check_case, truth};
use crate::param::Param;
use crate::types::SqlType;
use ash::expr::function::Evaluated;
use ash::expr::{Operator, OperatorExpr};
use ash::value::decimal;
use ash::{Expr, Value};

/// The digits after the point of a quotient of decimals. Ash has 34 significant ones.
const QUOTIENT_SCALE: &str = "40";

impl Translator<'_> {
    pub(super) fn operator(&mut self, op: &OperatorExpr, exact: bool) -> Translated<Operand> {
        match op.op {
            Operator::IsNil => self.is_nil(&op.left, &op.right),
            Operator::In => self.contains(&op.left, &op.right, exact),
            Operator::Eq
            | Operator::NotEq
            | Operator::LessThan
            | Operator::LessThanOrEqual
            | Operator::GreaterThan
            | Operator::GreaterThanOrEqual => {
                let left = self.operand(&op.left, true)?;
                let right = self.operand(&op.right, true)?;
                self.compare(op.op, left, right)
            }
            Operator::Plus | Operator::Minus | Operator::Times | Operator::Div => {
                let left = self.operand(&op.left, true)?;
                let right = self.operand(&op.right, true)?;
                self.arithmetic(op.op, left, right)
            }
            Operator::Concat => {
                let left = self.operand(&op.left, true)?;
                let right = self.operand(&op.right, true)?;
                if [&left, &right].iter().any(|o| matches!(o, Operand::Value(Value::Nil))) {
                    return Ok(Operand::Value(Value::Nil));
                }
                let (left, right) = (self.text(left)?, self.text(right)?);
                let is_ci = left.type_.is_ci() || right.type_.is_ci();
                let text = format!("({}::text || {}::text)", left.text, right.text);
                let sql = Sql { type_: SqlType::Text, ..combine(&left, &right, text) };
                Ok(if is_ci { sql.cast(SqlType::CiText) } else { sql }.into())
            }
            Operator::AndThen => self.and_then(&op.left, &op.right),
            Operator::OrElse => self.or_else(&op.left, &op.right),
        }
    }

    fn is_nil(&mut self, value: &Expr, is_nil: &Expr) -> Translated<Operand> {
        let Some(Value::Bool(is_nil)) = is_nil.to_value() else {
            return Err("`is_nil` with an expression on the right side".into());
        };
        // A stored value that can not be compared is still `NULL` or not.
        let operand = match value {
            Expr::Ref(reference) => self.any_reference(reference, true)?,
            // It does not matter here which of its operands is the result.
            Expr::Bool(..) => self.condition(value, true)?.into(),
            value => self.operand(value, true)?,
        };
        Ok(match operand {
            Operand::Value(value) => Operand::Value(Value::Bool(value.is_nil() == is_nil)),
            Operand::Sql(sql) => null_check(&sql, is_nil).into(),
        })
    }

    pub(super) fn compare(
        &mut self,
        op: Operator,
        left: Operand,
        right: Operand,
    ) -> Translated<Operand> {
        if [&left, &right].iter().any(|o| matches!(o, Operand::Value(Value::Nil))) {
            return Ok(Operand::Value(Value::Nil));
        }
        if let (Operand::Value(left), Operand::Value(right)) = (&left, &right) {
            // Both sides are known, though not from the expression alone.
            return match op.evaluate(left, right).map_err(|error| error.message_text())? {
                Evaluated::Known(value) => Ok(Operand::Value(value)),
                Evaluated::Unknown => Err(format!("`{}` of two values", op.symbol())),
            };
        }
        let (left, right) = self.alike(left, right);
        let is_equality = matches!(op, Operator::Eq | Operator::NotEq);
        if is_equality
            && let (Operand::Sql(sql), Operand::Value(value))
            | (Operand::Value(value), Operand::Sql(sql)) = (&left, &right)
            && is_never_equal(sql, value)
        {
            // Not equal, unless the expression is `nil`.
            let text = match op {
                Operator::Eq => format!("({} IS NULL AND NULL)", sql.text),
                _ => format!("({} IS NOT NULL OR NULL)", sql.text),
            };
            return Ok(Sql::bool(text).can_fail(sql.can_fail).into());
        }
        if is_equality && let Some(equal) = self.equal_to_any(&left, &right, op == Operator::Eq)? {
            return Ok(equal.into());
        }
        let (left, right) = self.comparable(left, right)?;
        if !is_equality && !(left.type_.is_ordered() && right.type_.is_ordered()) {
            return Err(format!("`{}` for a {}", op.symbol(), left.type_.name()));
        }
        let operator = match op {
            Operator::Eq => "=",
            Operator::NotEq => "<>",
            op => op.symbol(),
        };
        Ok(combine(&left, &right, format!("({} {operator} {})", left.text, right.text)).into())
    }
    /// Whether JSON is equal to a value, or not, when that is equal to more than one value in JSON.
    fn equal_to_any(
        &mut self,
        left: &Operand,
        right: &Operand,
        equal: bool,
    ) -> Translated<Option<Sql>> {
        let ((Operand::Sql(sql), Operand::Value(value))
        | (Operand::Value(value), Operand::Sql(sql))) = (left, right)
        else {
            return Ok(None);
        };
        let Some(values) = equal_values(sql, value).filter(|values| values.len() > 1) else {
            return Ok(None);
        };
        let operator = if equal { "= ANY" } else { "<> ALL" };
        let list = self.push(Param::array(sql.type_.clone(), values));
        let text = format!("({} {operator}({list}::{}[]))", sql.text, sql.type_.name());
        Ok(Some(combine(sql, sql, text)))
    }
    /// `is_distinct_from`, or the opposite.
    pub(super) fn is_distinct(
        &mut self,
        left: Operand,
        right: Operand,
        distinct: bool,
    ) -> Translated<Operand> {
        if let (Operand::Value(left), Operand::Value(right)) = (&left, &right) {
            let is_equal = ash::comparable::try_equal(left, right);
            let is_equal = is_equal.map_err(|error| error.message_text())?;
            return Ok(Operand::Value(Value::Bool(is_equal != distinct)));
        }
        let (left, right) = self.alike(left, right);
        if let Some(sql) = self.equal_to_any(&left, &right, !distinct)? {
            // The value is not `nil`, so `nil` is distinct from it.
            let text = format!("COALESCE({}, {distinct})", sql.text);
            return Ok(Sql { text, ..sql }.not_null().into());
        }
        let (left, right) = self.comparable(left, right)?;
        let not = if distinct { "" } else { "NOT " };
        let text = format!("({} IS {not}DISTINCT FROM {})", left.text, right.text);
        Ok(combine(&left, &right, text).not_null().into())
    }

    /// Whether a list contains a value: `value in list`, or `has(list, value)`. A `nil` in the list
    /// is not equal to anything.
    pub(super) fn contains(
        &mut self,
        value: &Expr,
        list: &Expr,
        exact: bool,
    ) -> Translated<Operand> {
        let value = self.operand(value, true)?;
        let is_nothing = matches!(value, Operand::Value(Value::Nil));
        let items: Vec<Operand> = match list {
            Expr::Value(Value::List(items)) => items.iter().cloned().map(Operand::Value).collect(),
            Expr::List(items) => self.operands(items)?,
            list => {
                let list = self.operand(list, true)?;
                return match is_nothing {
                    true => Ok(value),
                    false => self.contained(value, list, exact),
                };
            }
        };
        if is_nothing {
            return Ok(value);
        }
        let is_nil = |item: &Operand| matches!(item, Operand::Value(Value::Nil));
        let items: Vec<Operand> = items.into_iter().filter(|item| !is_nil(item)).collect();
        let value = match items.first() {
            Some(item) => self.like(value, item),
            None => value,
        };
        let Operand::Sql(sql) = &value else {
            // Only the items depend on the record.
            return self.is_one_of(value, items, false);
        };
        if items.is_empty() {
            return Ok(match exact {
                true => Sql::bool(format!("({} IS NULL AND NULL)", sql.text)).into(),
                false => Operand::Value(Value::Bool(false)),
            });
        }
        items.iter().try_for_each(|item| check_equality(&value, item))?;
        let known: Option<Vec<Vec<Param>>> = items
            .iter()
            .map(|item| match item {
                // There are no arrays of arrays with different sizes.
                Operand::Value(item) if !matches!(sql.type_, SqlType::Array(_)) => {
                    equal_values(sql, item)
                }
                _ => None,
            })
            .collect();
        if let Some(known) = known {
            let list = Param::array(sql.type_.clone(), known.concat());
            let type_ = list.type_.name();
            let list = self.push(list);
            let text = format!("({} = ANY({list}::{type_}))", sql.text);
            let (nullable, can_fail) = (sql.nullable, sql.can_fail);
            return Ok(Sql { nullable, can_fail, ..Sql::bool(text) }.into());
        }
        self.is_one_of(value, items, exact)
    }
    fn is_one_of(
        &mut self,
        value: Operand,
        items: Vec<Operand>,
        exact: bool,
    ) -> Translated<Operand> {
        let mut conditions = Vec::with_capacity(items.len());
        let mut can_fail = false;
        for item in items {
            let condition = match (&value, &item) {
                (Operand::Value(value), Operand::Value(item)) => {
                    let is_equal = ash::comparable::try_equal(value, item);
                    let is_equal = is_equal.map_err(|error| error.message_text())?;
                    truth(Operand::Value(Value::Bool(is_equal)), true)?
                }
                _ => truth(self.compare(Operator::Eq, value.clone(), item)?, true)?,
            };
            can_fail |= condition.can_fail;
            // An item that is `nil` does not make the result `nil`.
            conditions.push(match condition.nullable {
                true => format!("COALESCE({}, FALSE)", condition.text),
                false => condition.text,
            });
        }
        let text = format!("({})", conditions.join(" OR "));
        Ok(match value {
            _ if conditions.is_empty() => Operand::Value(Value::Bool(false)),
            Operand::Sql(value) if exact && value.nullable => {
                let text = format!("(CASE WHEN {} IS NOT NULL THEN {text} END)", value.text);
                Sql::bool(text).can_fail(can_fail || value.can_fail).into()
            }
            _ => Sql::bool(text).not_null().can_fail(can_fail).into(),
        })
    }
    /// Whether an array contains a value.
    fn contained(&mut self, value: Operand, list: Operand, exact: bool) -> Translated<Operand> {
        let list = match list {
            Operand::Value(Value::Nil) => return Ok(Operand::Value(Value::Nil)),
            Operand::Value(Value::List(items)) => {
                let items = items.iter().filter(|item| !item.is_nil()).cloned();
                return self.is_one_of(value, items.map(Operand::Value).collect(), exact);
            }
            Operand::Value(value) => return Err(format!("`in` for a {}", value.kind())),
            Operand::Sql(list) => list,
        };
        let item = item_of(&list)?;
        let value = self.like(value, &item.clone().into());
        check_equality(&value, &item.clone().into())?;
        if let Operand::Sql(value) = &value
            && (is_hash(value) || is_hash(&item))
            && value.ash_type != item.ash_type
        {
            return Err("a hash in a list of other values".into());
        }
        let (value, list) = match value {
            Operand::Value(value) => match fitting(&item, &value) {
                Some(param) => {
                    let value = self.push(param);
                    let ci = if item.type_.is_ci() { "::citext" } else { "" };
                    (Sql::new(format!("{value}{ci}"), item.type_.clone()).not_null(), list)
                }
                None if item.type_ == SqlType::Text => {
                    let list = list.cast(SqlType::Array(Box::new(SqlType::CiText)));
                    (self.bind(&value, &SqlType::CiText)?, list)
                }
                None => {
                    return Err(format!("a {} in a {}", value.kind(), list.type_.name()));
                }
            },
            Operand::Sql(value) if value.type_ == item.type_ => (value, list),
            Operand::Sql(value) if value.type_.is_text() && item.type_.is_text() => {
                let array = SqlType::Array(Box::new(SqlType::CiText));
                (value.cast(SqlType::CiText), list.cast(array))
            }
            Operand::Sql(value) => {
                return Err(format!("a {} in a {}", value.type_.name(), list.type_.name()));
            }
        };
        let found = format!("({} = ANY({}))", value.text, list.text);
        if !exact {
            return Ok(combine(&value, &list, found).into());
        }
        let text = format!(
            "(CASE WHEN {} IS NOT NULL AND {} IS NOT NULL THEN COALESCE({found}, FALSE) END)",
            value.text, list.text
        );
        Ok(combine(&value, &list, text).into())
    }

    /// `left && right`: `left` when that is `nil` or `false`, and otherwise `right`.
    fn and_then(&mut self, left: &Expr, right: &Expr) -> Translated<Operand> {
        // Ash evaluates both sides, so both have to be known, also when the left one decides.
        let (left, right) = (self.operand(left, true)?, self.operand(right, true)?);
        let left = match left {
            Operand::Value(value) if value.is_truthy() => return Ok(right),
            Operand::Value(value) => return Ok(Operand::Value(value)),
            Operand::Sql(left) => left,
        };
        if left.type_ != SqlType::Bool {
            let is_true = truth(left.clone().into(), false)?.text;
            let (otherwise, right) = if can_be_false(&left) {
                let mut both = self.same_type(vec![left.clone().into(), right])?.into_iter();
                let (Some(left), Some(right)) = (both.next(), both.next()) else {
                    return Err("`&&`".into());
                };
                (format!(" ELSE {}", left.text), right)
            } else {
                (String::new(), self.same_type(vec![right])?.remove(0))
            };
            let text = format!("(CASE WHEN {is_true} THEN {}{otherwise} END)", right.text);
            let can_fail = left.can_fail || right.can_fail;
            return Ok(Sql { text, nullable: true, can_fail, ..right }.into());
        }
        let right = self.typed(right, &SqlType::Bool)?;
        let text =
            format!("(CASE {} WHEN TRUE THEN {} WHEN FALSE THEN FALSE END)", left.text, right.text);
        Ok(combine(&left, &right, text).into())
    }
    /// `left || right`: `left`, unless that is `nil` or `false`.
    fn or_else(&mut self, left: &Expr, right: &Expr) -> Translated<Operand> {
        let (left, right) = (self.operand(left, true)?, self.operand(right, true)?);
        let left = match left {
            Operand::Value(value) if value.is_truthy() => return Ok(Operand::Value(value)),
            Operand::Value(_) => return Ok(right),
            Operand::Sql(left) => left,
        };
        if left.type_ == SqlType::Bool {
            let right = self.typed(right, &SqlType::Bool)?;
            let text = format!("(CASE WHEN {} THEN TRUE ELSE {} END)", left.text, right.text);
            let nullable = right.nullable;
            return Ok(Sql { nullable, ..combine(&left, &right, text) }.into());
        }
        let is_true = match can_be_false(&left) {
            true => Some(truth(left.clone().into(), false)?.text),
            false => None,
        };
        let mut both = self.same_type(vec![left.into(), right])?.into_iter();
        let (Some(left), Some(right)) = (both.next(), both.next()) else {
            return Err("`||`".into());
        };
        let text = match is_true {
            Some(is_true) => {
                format!("(CASE WHEN {is_true} THEN {} ELSE {} END)", left.text, right.text)
            }
            None => format!("COALESCE({}, {})", left.text, right.text),
        };
        let can_fail = left.can_fail || right.can_fail;
        Ok(Sql { text, nullable: right.nullable, can_fail, ..left }.into())
    }

    // ------------------------------------------------------------------------------ Arithmetic

    pub(super) fn arithmetic(
        &mut self,
        op: Operator,
        left: Operand,
        right: Operand,
    ) -> Translated<Operand> {
        if [&left, &right].iter().any(|o| matches!(o, Operand::Value(Value::Nil))) {
            return Ok(Operand::Value(Value::Nil));
        }
        let (left, right) = self.alike(left, right);
        let (left_type, right_type) = (type_of(&left)?, type_of(&right)?);
        if !(left_type.is_number() && right_type.is_number()) {
            return self.temporal(op, (left, left_type), (right, right_type));
        }
        let types = [&left_type, &right_type];
        let type_ = if types.contains(&&SqlType::Decimal) {
            SqlType::Decimal
        } else if op == Operator::Div || types.contains(&&SqlType::Float) {
            SqlType::Float
        } else {
            // Integers can have any size in between.
            SqlType::WideInt
        };
        let (left, right) = (self.typed(left, &type_)?, self.typed(right, &type_)?);
        let text = match (op, &type_) {
            (Operator::Div, SqlType::Decimal) => {
                format!("(round({}, {QUOTIENT_SCALE}) / {})", left.text, right.text)
            }
            _ => format!("({} {} {})", left.text, op.symbol(), right.text),
        };
        // A result that a float can not represent is an error, also when it is too small.
        let can_fail = op == Operator::Div || type_ == SqlType::Float;
        let can_fail = can_fail || left.can_fail || right.can_fail;
        let nullable = left.nullable || right.nullable;
        Ok(Sql { nullable, can_fail, ..Sql::new(text, type_) }.into())
    }
    fn temporal(
        &mut self,
        op: Operator,
        (left, left_type): (Operand, SqlType),
        (right, right_type): (Operand, SqlType),
    ) -> Translated<Operand> {
        use SqlType::{Date, Int, Interval, Naive, Time, Utc};
        let refused = format!("{} {} {}", left_type.name(), op.symbol(), right_type.name());
        match (op, &left_type, &right_type) {
            (Operator::Plus, Interval, Date | Naive | Utc) => {
                self.shift(right, right_type, left, false).map(Operand::Sql)
            }
            (Operator::Plus | Operator::Minus, Date | Naive | Utc, Interval) => {
                self.shift(left, left_type, right, op == Operator::Minus).map(Operand::Sql)
            }
            (Operator::Plus | Operator::Minus, Interval, Interval) => {
                let (left, right) = (self.typed(left, &Interval)?, self.typed(right, &Interval)?);
                let text = format!("({} {} {})", left.text, op.symbol(), right.text);
                let sql = Sql { type_: Interval, ..combine(&left, &right, text) };
                Ok(sql.can_fail(true).into())
            }
            (Operator::Times, Interval, Int) | (Operator::Times, Int, Interval) => {
                let swap = left_type == Int;
                let (interval, factor) = if swap { (right, left) } else { (left, right) };
                let interval = self.typed(interval, &Interval)?;
                let factor = self.typed(factor, &SqlType::Float)?;
                let text = format!("({} * {})", interval.text, factor.text);
                let sql = Sql { type_: Interval, ..combine(&interval, &factor, text) };
                Ok(sql.can_fail(true).into())
            }
            (Operator::Minus, Date, Date) => {
                let (left, right) = (self.typed(left, &Date)?, self.typed(right, &Date)?);
                let text = format!("({} - {})::bigint", left.text, right.text);
                Ok(Sql { type_: Int, ..combine(&left, &right, text) }.into())
            }
            // The number of seconds, rounded down.
            (Operator::Minus, Utc, Utc) | (Operator::Minus, Time, Time) => {
                let left = self.typed(left, &left_type)?;
                let right = self.typed(right, &right_type)?;
                let difference = format!("{} - {}", left.text, right.text);
                let text = format!("floor(extract(epoch FROM ({difference})))::bigint");
                Ok(Sql { type_: Int, ..combine(&left, &right, text) }.into())
            }
            _ => Err(refused),
        }
    }
    /// Moves a date or datetime by an interval.
    pub(super) fn shift(
        &mut self,
        value: Operand,
        type_: SqlType,
        interval: Operand,
        back: bool,
    ) -> Translated<Sql> {
        if type_ == SqlType::Date {
            match &interval {
                Operand::Value(Value::Duration(duration)) if !duration.has_time() => {}
                _ => return Err("moving a date by an interval that can have hours".into()),
            }
        }
        let value = self.typed(value, &type_)?;
        let interval = self.typed(interval, &SqlType::Interval)?;
        let sign = if back { "-" } else { "+" };
        let mut text = format!("({} {sign} {})", value.text, interval.text);
        if type_ == SqlType::Date {
            text.push_str("::date");
        }
        // The result can be a date that PostgreSQL does not have.
        Ok(Sql { type_, ..combine(&value, &interval, text) }.can_fail(true))
    }

    /// Something that has to be a text.
    pub(super) fn text(&mut self, operand: Operand) -> Translated<Sql> {
        match operand {
            Operand::Sql(sql) if sql.type_.is_text() => check_case(&sql).map(|()| sql),
            Operand::Sql(sql) if sql.type_ == SqlType::Unknown => Ok(sql.cast(SqlType::Text)),
            Operand::Sql(sql) => Err(format!("a {} as a text", sql.type_.name())),
            Operand::Value(value) => match natural_type(&value) {
                Some(type_) if type_.is_text() => self.bind(&value, &type_),
                _ => Err(format!("a value of the kind {} as a text", value.kind())),
            },
        }
    }
}

pub(super) fn type_of(operand: &Operand) -> Translated<SqlType> {
    match operand {
        Operand::Sql(sql) => Ok(sql.type_.clone()),
        Operand::Value(value) => {
            natural_type(value).ok_or_else(|| format!("a value of the kind {}", value.kind()))
        }
    }
}
/// An element of an array, without a text of its own.
pub(super) fn item_of(list: &Sql) -> Translated<Sql> {
    let SqlType::Array(type_) = &list.type_ else {
        return Err(format!("a {} as a list", list.type_.name()));
    };
    check_case(list)?;
    let ash_type = list.ash_type.as_ref().and_then(|(type_, constraints)| {
        let (type_, constraints) = ash::types::new_type::unwrap(type_, constraints);
        Some((type_.array_inner()?.clone(), ash::types::item_constraints(&constraints).clone()))
    });
    let item = Sql::new(String::new(), (**type_).clone());
    Ok(match ash_type {
        Some(ash_type) => item.stored_as(ash_type),
        None => item,
    })
}
pub(super) fn null_check(sql: &Sql, is_nil: bool) -> Sql {
    let not = if is_nil { "" } else { "NOT " };
    Sql::bool(format!("({} IS {not}NULL)", sql.text)).not_null().can_fail(sql.can_fail)
}
/// Whether something that is not a boolean can be `false`.
fn can_be_false(sql: &Sql) -> bool {
    sql.type_ == SqlType::Json || sql.false_text != FalseText::String
}
/// The result of an operator on two expressions, a condition unless it is given another type.
pub(super) fn combine(left: &Sql, right: &Sql, text: String) -> Sql {
    Sql {
        nullable: left.nullable || right.nullable,
        can_fail: left.can_fail || right.can_fail,
        ..Sql::bool(text)
    }
}
/// Whether no value of the type of an expression can be equal to a value. Input can contain texts
/// for fields of other types, and texts that PostgreSQL can not store.
fn is_never_equal(sql: &Sql, value: &Value) -> bool {
    use SqlType::*;
    if is_hash(sql) {
        // Nothing has the hash of a value that can not be hashed.
        return !matches!(value, Value::Hmac(_)) && fitting(sql, value).is_none();
    }
    let Some(text) = value.as_str() else { return false };
    match sql.type_ {
        Int | WideInt | Float | Date | Time | Naive | Utc | Interval => true,
        Decimal => decimal::parse(text).is_none(),
        Bool => !matches!(text, "true" | "false"),
        Text | CiText => text.contains('\0'),
        _ => false,
    }
}
