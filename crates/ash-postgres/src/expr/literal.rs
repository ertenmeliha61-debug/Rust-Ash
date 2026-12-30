//! Bringing the operands of an operator to the same type, without changing what they mean.

use super::{FalseText, Operand, Sql, Translated, Translator, check_case};
use crate::param::{Param, parse_uuid};
use crate::types::SqlType;
use ash::types::new_type;
use ash::value::decimal;
use ash::{Keyword, TypeRef, Value, comparable, types};
use bigdecimal::BigDecimal;

/// The integers up to this one are all different as floats.
const MAX_EXACT_FLOAT: i128 = 1 << 53;

/// The type that a value has on its own.
pub(super) fn natural_type(value: &Value) -> Option<SqlType> {
    Some(match value {
        Value::Bool(_) => SqlType::Bool,
        Value::Int(value) if i64::try_from(*value).is_ok() => SqlType::Int,
        Value::Int(_) => SqlType::WideInt,
        Value::Float(_) => SqlType::Float,
        Value::Decimal(_) => SqlType::Decimal,
        Value::Str(_) | Value::Atom(_) => SqlType::Text,
        Value::CiString(_) => SqlType::CiText,
        Value::Binary(_) => SqlType::Bytes,
        Value::Date(_) => SqlType::Date,
        Value::Time(_) => SqlType::Time,
        Value::NaiveDateTime(_) => SqlType::Naive,
        Value::DateTime(_) => SqlType::Utc,
        Value::Duration(_) => SqlType::Interval,
        Value::List(items) => {
            let mut types = items.iter().filter(|item| !item.is_nil()).map(natural_type);
            let first = types.next().unwrap_or(Some(SqlType::Text))?;
            let item = types.try_fold(first, |type_, other| common_type(&type_, &other?))?;
            SqlType::Array(Box::new(item))
        }
        _ => return None,
    })
}
/// The type that can hold the values of both types, and compares them like Ash does.
fn common_type(left: &SqlType, right: &SqlType) -> Option<SqlType> {
    Some(match (left, right) {
        (left, right) if left == right => left.clone(),
        (left, right) if left.is_integer() && right.is_integer() => SqlType::WideInt,
        (SqlType::Float, right) if right.is_integer() => SqlType::Float,
        (left, SqlType::Float) if left.is_integer() => SqlType::Float,
        (left, right) if left.is_number() && right.is_number() => SqlType::Decimal,
        (left, right) if left.is_text() && right.is_text() => SqlType::CiText,
        // A UUID is its text in Ash.
        (SqlType::Uuid, text) | (text, SqlType::Uuid) if text.is_text() => text.clone(),
        _ => return None,
    })
}

impl Translator<'_> {
    /// Two operands with types that PostgreSQL can compare. At least one of them is not a value.
    pub(super) fn comparable(&mut self, left: Operand, right: Operand) -> Translated<(Sql, Sql)> {
        check_equality(&left, &right)?;
        match (left, right) {
            (Operand::Sql(left), Operand::Value(right)) => self.with_value(left, &right),
            (Operand::Value(left), Operand::Sql(right)) => {
                let (right, left) = self.with_value(right, &left)?;
                Ok((left, right))
            }
            (Operand::Sql(left), Operand::Sql(right)) => {
                if (is_hash(&left) || is_hash(&right)) && left.ash_type != right.ash_type {
                    return Err("a hash with something else, or with another key".into());
                }
                let is_untyped = |sql: &Sql| sql.type_ == SqlType::Json && sql.ash_type.is_none();
                if is_untyped(&left) && is_untyped(&right) {
                    return Ok((text_of_booleans(left), text_of_booleans(right)));
                }
                if left.type_ == right.type_ || left.type_.is_integer() && right.type_.is_integer()
                {
                    return Ok((left, right));
                }
                // As floats, large integers would be equal to others.
                if left.type_.is_integer() && right.type_ == SqlType::Float {
                    let right = self.exact(right, &left.type_)?;
                    return Ok((left, right));
                }
                if left.type_ == SqlType::Float && right.type_.is_integer() {
                    let left = self.exact(left, &right.type_)?;
                    return Ok((left, right));
                }
                let type_ = common_type(&left.type_, &right.type_).ok_or_else(|| {
                    format!("a {} with a {}", left.type_.name(), right.type_.name())
                })?;
                Ok((self.convert(left, &type_)?, self.convert(right, &type_)?))
            }
            (Operand::Value(_), Operand::Value(_)) => Err("two values".into()),
        }
    }
    /// A value to compare with something. The other side is only converted when there is no other
    /// way, so that indexes can be used.
    fn with_value(&mut self, sql: Sql, value: &Value) -> Translated<(Sql, Sql)> {
        // In Ash, a boolean is equal to its text.
        if let (SqlType::Bool, Some(text @ ("true" | "false"))) = (&sql.type_, value.as_str()) {
            let value = self.bind(&Value::Bool(text == "true"), &SqlType::Bool)?;
            return Ok((sql, value));
        }
        let before = Param::before_everything(value, &sql.type_);
        if let Some(param) = before.or_else(|| fitting(&sql, value)) {
            let value = self.bind_param(param);
            return Ok((sql, value));
        }
        let mismatch = format!("a {} with a value of the kind {}", sql.type_.name(), value.kind());
        let (type_, value) = match (&sql.type_, value) {
            (SqlType::Int | SqlType::WideInt, Value::Int(_)) => {
                return Ok((sql, self.bind(value, &SqlType::WideInt)?));
            }
            // A float with a fraction has an exact decimal, which integers can be compared with.
            (SqlType::Int | SqlType::WideInt, Value::Float(float)) => {
                let exact = BigDecimal::try_from(*float).map_err(|_| mismatch)?;
                return Ok((sql, self.bind(&exact.into(), &SqlType::Decimal)?));
            }
            (SqlType::Int | SqlType::WideInt, Value::Decimal(_)) => {
                return Ok((sql, self.bind(value, &SqlType::Decimal)?));
            }
            (SqlType::Float, Value::Decimal(_)) => (SqlType::Decimal, value),
            (SqlType::Float, Value::Int(_)) => {
                let sql = self.exact(sql, &SqlType::WideInt)?;
                return Ok((sql, self.bind(value, &SqlType::WideInt)?));
            }
            (SqlType::Text, Value::CiString(_)) => (SqlType::CiText, value),
            // Not the text of a UUID, so that only the text can be compared.
            (SqlType::Uuid, Value::Str(_)) => {
                let sql = sql.cast(SqlType::Text);
                return Ok((sql, self.bind(value, &SqlType::Text)?));
            }
            _ => return Err(mismatch),
        };
        let sql = self.convert(sql, &type_)?;
        let value = self.bind(value, &type_)?;
        Ok((sql, value))
    }
    fn bind_param(&mut self, param: Param) -> Sql {
        let type_ = param.type_.clone();
        if param.is_null() {
            return Sql::new(format!("NULL::{}", type_.name()), type_);
        }
        let text = self.push(param);
        let text = if type_.is_ci() { format!("{text}::{}", type_.name()) } else { text };
        Sql::new(text, type_).not_null()
    }

    /// Operands as expressions of one type, such as the branches of a condition.
    pub(super) fn same_type(&mut self, operands: Vec<Operand>) -> Translated<Vec<Sql>> {
        let false_text = common_false_text(&operands);
        let mixed_case = mixes_case(&operands);
        let types = operands.iter().filter_map(|operand| match operand {
            Operand::Sql(sql) => Some((is_hash(sql), &sql.ash_type)),
            Operand::Value(_) => None,
        });
        if let Some((_, type_)) = types.clone().find(|(is_hash, _)| *is_hash)
            && types.clone().any(|(_, other)| other != type_)
        {
            return Err("a hash in the same place as something else".into());
        }
        // Values adapt to the type of the expressions, when they fit.
        let known = operands.iter().find_map(|operand| match operand {
            Operand::Sql(sql) => Some(sql.clone()),
            Operand::Value(_) => None,
        });
        if let Some(known) = known {
            let mut items = Vec::with_capacity(operands.len());
            for operand in &operands {
                items.push(match operand {
                    Operand::Sql(sql) if sql.type_ == known.type_ => Some(Err(sql.clone())),
                    Operand::Sql(_) => None,
                    Operand::Value(value) => fitting(&known, value).map(Ok),
                });
            }
            if let Some(items) = items.into_iter().collect::<Option<Vec<_>>>() {
                let is_same = |item: &Result<Param, Sql>| match item {
                    Ok(_) => true,
                    Err(sql) => sql.ash_type == known.ash_type,
                };
                let is_same = items.iter().all(is_same) && known.false_text == false_text;
                let ash_type = known.ash_type.clone().filter(|_| is_same);
                let sql = |item| match item {
                    Ok(param) => self.bind_param(param),
                    Err(sql) => sql,
                };
                let items = items.into_iter().map(sql).map(|sql| Sql {
                    ash_type: ash_type.clone(),
                    false_text,
                    mixed_case,
                    ..sql
                });
                return Ok(items.collect());
            }
        }
        let mut type_: Option<SqlType> = None;
        for operand in &operands {
            let next = match operand {
                Operand::Value(Value::Nil) => continue,
                Operand::Value(value) => natural_type(value)
                    .ok_or_else(|| format!("a value of the kind {}", value.kind()))?,
                Operand::Sql(sql) => sql.type_.clone(),
            };
            type_ = Some(match type_ {
                None => next,
                Some(type_) => common_type(&type_, &next).ok_or_else(|| {
                    format!("a {} in the same place as a {}", type_.name(), next.name())
                })?,
            });
        }
        let type_ = type_.ok_or("only `nil`s")?;
        operands
            .into_iter()
            .map(|operand| Ok(Sql { false_text, mixed_case, ..self.typed(operand, &type_)? }))
            .collect()
    }
    /// An operand as another type that can hold it.
    pub(super) fn typed(&mut self, operand: Operand, type_: &SqlType) -> Translated<Sql> {
        match operand {
            Operand::Sql(sql) => self.convert(sql, type_),
            Operand::Value(Value::Int(value)) if *type_ == SqlType::Float => {
                self.bind(&Value::Float(value as f64), type_)
            }
            Operand::Value(value) => self.bind(&value, type_),
        }
    }
    pub(super) fn convert(&mut self, sql: Sql, type_: &SqlType) -> Translated<Sql> {
        Ok(match (&sql.type_, type_) {
            (from, to) if from == to => sql,
            (SqlType::Int, SqlType::WideInt)
            | (SqlType::Int | SqlType::WideInt, SqlType::Float | SqlType::Decimal)
            | (SqlType::Uuid, SqlType::Text)
            | (SqlType::Text, SqlType::CiText)
            | (SqlType::CiText, SqlType::Text) => sql.cast(type_.clone()),
            (SqlType::Uuid, SqlType::CiText) => sql.cast(SqlType::Text).cast(SqlType::CiText),
            (SqlType::Float, SqlType::Decimal) => self.to_decimal(sql),
            (from, to) => return Err(format!("a {} as a {}", from.name(), to.name())),
        })
    }
    /// The exact value of a float, to compare it with integers of a type.
    fn exact(&mut self, sql: Sql, type_: &SqlType) -> Translated<Sql> {
        if self.scopes.iter().any(|scope| scope.is_index()) {
            return Err("an integer with a float in the condition of an index".into());
        }
        // The shortest decimal that stands for a float is not its value from 2^53 on. After dividing
        // it by a power of two, a larger one fits into the integers of PostgreSQL.
        let larger = match type_ {
            SqlType::Int => "",
            _ => {
                " WHEN abs(f) >= 9223372036854775808 AND abs(f) < 'Infinity' THEN \
                 (f / power(2::float8, floor(ln(abs(f)) / ln(2::float8)) - 61))::bigint \
                 * power(2::numeric, floor(ln(abs(f)) / ln(2::float8))::numeric - 61)"
            }
        };
        let text = format!(
            "(SELECT CASE WHEN abs(f) >= 9007199254740992 AND f >= -9223372036854775808 \
             AND f < 9223372036854775808 THEN f::bigint::numeric{larger} ELSE f::text::numeric END \
             FROM (SELECT {} AS f) AS \"float\")",
            sql.text
        );
        Ok(Sql { text, type_: SqlType::Decimal, ash_type: None, ..sql })
    }
    /// The shortest decimal that stands for a float, like in Ash. The cast of PostgreSQL only keeps
    /// 15 digits.
    pub(super) fn to_decimal(&self, sql: Sql) -> Sql {
        sql.cast(SqlType::Text).cast(SqlType::Decimal)
    }
}

/// The value in the type of an expression, when comparing it with that means the same as comparing
/// the values in Ash.
pub(super) fn fitting(sql: &Sql, value: &Value) -> Option<Param> {
    let type_ = &sql.type_;
    if value.is_nil() {
        return Some(Param::null(type_.clone()));
    }
    if is_hash(sql) && *type_ == SqlType::Bytes {
        return hashed(sql, value).and_then(|hash| Param::new(&hash, type_).ok());
    }
    if let Some(stored) = stored(sql, value) {
        return Param::new(&stored, type_).ok();
    }
    let converted;
    let value = match (type_, value) {
        (SqlType::Int | SqlType::WideInt, Value::Float(float)) => {
            let int = *float as i128;
            if int as f64 != *float || int.abs() > MAX_EXACT_FLOAT {
                return None;
            }
            converted = Value::Int(int);
            &converted
        }
        (SqlType::Float, Value::Int(int)) if int.abs() <= MAX_EXACT_FLOAT => {
            converted = Value::Float(*int as f64);
            &converted
        }
        (SqlType::Decimal, Value::Int(_) | Value::Float(_)) => {
            converted = decimal::from_number(value)?.into();
            &converted
        }
        (SqlType::Decimal, Value::Str(text)) => {
            converted = decimal::parse(text)?.into();
            &converted
        }
        (SqlType::Uuid, Value::Str(text)) => {
            parse_uuid(text)?;
            value
        }
        // Without a type, a value could be stored in another way.
        (SqlType::Json, Value::Bool(_) | Value::Int(_) | Value::Str(_) | Value::Atom(_))
            if sql.ash_type.is_none() =>
        {
            value
        }
        (SqlType::Json, Value::Float(float)) if sql.ash_type.is_none() && float.is_finite() => {
            value
        }
        (SqlType::Json | SqlType::Array(_), _) => return None,
        (SqlType::CiText, Value::Str(_) | Value::Atom(_)) => value,
        (SqlType::Bytes, Value::Str(_)) => value,
        (type_, value) if natural_type(value).as_ref() == Some(type_) => value,
        _ => return None,
    };
    Param::new(value, type_).ok()
}
/// All values of the type of an expression that are equal to a value. Only untyped JSON has more than
/// one, where `true` is equal to the text `"true"`.
pub(super) fn equal_values(sql: &Sql, value: &Value) -> Option<Vec<Param>> {
    let first = fitting(sql, value)?;
    let other = match value {
        _ if sql.type_ != SqlType::Json || sql.ash_type.is_some() => None,
        Value::Bool(value) => Some(Value::from(value.to_string())),
        value => match value.as_text() {
            Some("true") => Some(Value::Bool(true)),
            Some("false") => Some(Value::Bool(false)),
            _ => None,
        },
    };
    let other = other.and_then(|other| Param::new(&other, &sql.type_).ok());
    Some([first].into_iter().chain(other).collect())
}
/// Untyped JSON in which `true` and `"true"` are the same, for comparing it with other JSON.
fn text_of_booleans(sql: Sql) -> Sql {
    let text = format!(
        "(CASE jsonb_typeof({0}) WHEN 'boolean' THEN to_jsonb({0} #>> '{{}}') ELSE {0} END)",
        sql.text
    );
    Sql { text, ..sql }
}
/// What the text `false` stands for in any of several operands. Values with another text fit to
/// everything.
fn common_false_text(operands: &[Operand]) -> FalseText {
    let mut texts = operands.iter().filter_map(|operand| match operand {
        Operand::Sql(sql) => Some(sql.false_text),
        Operand::Value(Value::Bool(false)) => Some(FalseText::Atom),
        Operand::Value(value) => (value.as_text() == Some("false")).then_some(FalseText::String),
    });
    let first = texts.next().unwrap_or(FalseText::String);
    if texts.all(|other| other == first) { first } else { FalseText::Unclear }
}
/// Whether a value has texts for which case matters. The ones without letters, such as the empty one,
/// are less than all letters, and so compared in the same way as a `:ci_string`.
fn has_case(value: &Value) -> bool {
    match value {
        Value::List(items) => items.iter().any(has_case),
        Value::CiString(_) => false,
        value => value.as_text().is_some_and(|text| text.chars().any(|char| char >= 'A')),
    }
}
/// Whether some operands are compared with case, and others are `:ci_string`s.
fn mixes_case(operands: &[Operand]) -> bool {
    fn has_ci(value: &Value) -> bool {
        match value {
            Value::List(items) => items.iter().any(has_ci),
            value => matches!(value, Value::CiString(_)),
        }
    }
    let is_ci = operands.iter().any(|operand| match operand {
        Operand::Sql(sql) => sql.type_.is_ci(),
        Operand::Value(value) => has_ci(value),
    });
    let is_cased = operands.iter().any(|operand| match operand {
        Operand::Sql(sql) => !sql.type_.is_ci() || sql.mixed_case,
        Operand::Value(value) => has_case(value),
    });
    is_ci && is_cased
}
/// Refuses operands that Ash finds equal when SQL does not, or the other way around. The case of a text
/// that can be a `:ci_string` does not matter when the other side is one in any case.
pub(super) fn check_equality(left: &Operand, right: &Operand) -> Translated<()> {
    for (operand, other) in [(left, right), (right, left)] {
        let Operand::Sql(sql) = operand else { continue };
        let ignores_case = match other {
            Operand::Sql(other) => other.type_.is_ci() && !other.mixed_case,
            Operand::Value(value) => matches!(value, Value::CiString(_)) || !has_case(value),
        };
        if !ignores_case {
            check_case(sql)?;
        }
        // As a part of JSON, a `:ci_string` is a text with case.
        let is_nothing = matches!(other, Operand::Value(value) if is_nothing(value));
        if !is_nothing
            && *sql.type_.item() == SqlType::Json
            && let Some((type_, constraints)) = &sql.ash_type
            && has_ci_string(type_, constraints, &mut vec![])
        {
            return Err(format!("a comparison of the type {type_}, which has a :ci_string"));
        }
    }
    Ok(())
}
fn is_nothing(value: &Value) -> bool {
    value.is_nil() || value.as_list().is_some_and(|items| items.is_empty())
}
/// Whether values of a type can contain a `:ci_string`. The types that were `seen` can contain
/// themselves.
fn has_ci_string(
    type_: &TypeRef,
    constraints: &Keyword,
    seen: &mut Vec<(TypeRef, Keyword)>,
) -> bool {
    if SqlType::of_storage(&types::storage_type(type_, constraints)).is_some_and(|t| t.is_ci()) {
        return true;
    }
    let this = (type_.clone(), constraints.clone());
    if seen.contains(&this) {
        return false;
    }
    seen.push(this);
    let (type_, constraints) = new_type::unwrap(type_, constraints);
    if let Some(inner) = type_.array_inner() {
        return has_ci_string(inner, types::item_constraints(&constraints), seen);
    }
    if let Some(resource) = type_.module().and_then(|module| module.embedded_resource()) {
        return (resource.attributes().iter())
            .any(|attribute| has_ci_string(&attribute.type_, &attribute.constraints, seen));
    }
    // The fields of maps, tuples and structs, and the types of unions.
    (types::referenced_types(&type_, &constraints).iter())
        .any(|(type_, constraints, _)| has_ci_string(type_, constraints, seen))
}
/// Whether an expression has the type `:hmac`, or is a list of that. Its values are hashes, which are
/// only equal to the values that were hashed.
pub(super) fn is_hash(sql: &Sql) -> bool {
    let Some((type_, constraints)) = &sql.ash_type else { return false };
    let (type_, constraints) = new_type::unwrap(type_, constraints);
    let type_ = match type_.array_inner() {
        Some(inner) => new_type::unwrap(inner, types::item_constraints(&constraints)).0,
        None => type_,
    };
    &*type_.name() == "Ash.Type.HMAC"
}
/// The hash of a value. `None` when it can not be one of the values that were hashed.
fn hashed(sql: &Sql, value: &Value) -> Option<Value> {
    let (type_, constraints) = sql.ash_type.as_ref()?;
    let value = types::cast_input(type_, value.clone(), constraints).ok()?;
    let hash = types::dump_to_native(type_, value, constraints).ok()?;
    matches!(hash, Value::Binary(_)).then_some(hash)
}
/// The form in which the type of an expression stores a value, unless a part of it gets lost.
fn stored(sql: &Sql, value: &Value) -> Option<Value> {
    let (type_, constraints) = sql.ash_type.as_ref()?;
    let stored = types::dump_to_native(type_, value.clone(), constraints).ok()?;
    let read = types::cast_stored(type_, stored.clone(), constraints).ok()?;
    let is_same = comparable::try_equal(&read, value).ok()? && !stored.is_nil();
    is_same.then_some(stored)
}
