//! Functions.

use super::operators::{combine, item_of, null_check, type_of};
use super::{FalseText, Operand, Sql, Translated, Translator, column_type};
use crate::param::Param;
use crate::types::{SqlType, quote};
use ash::config::LengthCount;
use ash::expr::{FunctionExpr, RefField};
use ash::types::{self, StorageType, new_type};
use ash::value::Duration;
use ash::{Expr, Keyword, TypeRef, Value};

impl Translator<'_> {
    pub(super) fn function(&mut self, call: &FunctionExpr, exact: bool) -> Translated<Operand> {
        let name = call.func.name();
        let refused = || Err(format!("the function `{name}` with these arguments"));
        match (name.as_str(), &call.args[..]) {
            ("if", [condition, when_true, rest @ ..]) => {
                let condition = self.condition(condition, false)?;
                let when_true = self.only_if(&condition, true, |t| t.operand(when_true, exact))?;
                let when_false = match rest.first() {
                    Some(when_false) => {
                        self.only_if(&condition, false, |t| t.operand(when_false, exact))?
                    }
                    None => Operand::Value(Value::Nil),
                };
                if let (Operand::Value(Value::Nil), Operand::Value(Value::Nil)) =
                    (&when_true, &when_false)
                {
                    return Ok(Operand::Value(Value::Nil));
                }
                let branches = self.same_type(vec![when_true, when_false])?;
                let [when_true, when_false] = &branches[..] else { return refused() };
                let text = format!(
                    "(CASE WHEN {} THEN {} ELSE {} END)",
                    condition.text, when_true.text, when_false.text
                );
                let can_fail = branches.iter().any(|branch| branch.can_fail) || condition.can_fail;
                let nullable = branches.iter().any(|branch| branch.nullable);
                Ok(Sql { text, nullable, can_fail, ..when_true.clone() }.into())
            }
            ("is_nil", [value]) => {
                let value = self.operand(value, true)?;
                Ok(match value {
                    Operand::Value(value) => Operand::Value(Value::Bool(value.is_nil())),
                    Operand::Sql(sql) => null_check(&sql, true).into(),
                })
            }
            ("is_distinct_from" | "is_not_distinct_from", [left, right]) => {
                let (left, right) = (self.operand(left, true)?, self.operand(right, true)?);
                self.is_distinct(left, right, name == "is_distinct_from")
            }
            ("type", [value, type_, constraints @ ..]) => {
                let type_ = type_.as_value().and_then(Value::as_type).cloned();
                let constraints = constraints.first().and_then(Expr::as_value);
                let constraints = constraints.and_then(Value::as_keyword).cloned();
                let Some(type_) = type_ else { return refused() };
                let value = self.operand(value, true)?;
                self.type_(value, type_, constraints.unwrap_or_default())
            }
            ("get_path", [value, path]) => self.get_path(value, path),
            ("count_nils", [Expr::List(items)]) => {
                let mut texts = Vec::with_capacity(items.len());
                let mut can_fail = false;
                for item in self.operands(items)? {
                    texts.push(match item {
                        Operand::Sql(sql) => {
                            can_fail |= sql.can_fail;
                            sql.text
                        }
                        Operand::Value(Value::Nil) => "NULL".to_owned(),
                        Operand::Value(_) => "TRUE".to_owned(),
                    });
                }
                let text = format!("num_nulls({})::bigint", texts.join(", "));
                Ok(Sql::new(text, SqlType::Int).not_null().can_fail(can_fail).into())
            }
            ("fragment", _) => self.fragment(call),
            ("has", [list, value]) => self.contains(value, list, exact),
            (_, args) => {
                let args = self.operands(args)?;
                // The other functions are `nil` when an argument is.
                if args.iter().any(|arg| matches!(arg, Operand::Value(Value::Nil))) {
                    return Ok(Operand::Value(Value::Nil));
                }
                let sql = self.function_of_values(&name, args)?;
                sql.map_or_else(refused, |sql| Ok(sql.into()))
            }
        }
    }
    /// The functions whose arguments are evaluated first. `None` when the arguments do not fit.
    fn function_of_values(&mut self, name: &str, args: Vec<Operand>) -> Translated<Option<Sql>> {
        let mut args = args.into_iter();
        match (name, args.next(), args.next(), args.next(), args.next()) {
            (name, Some(value), None, ..) => self.function_of_one(name, value),
            (name, Some(left), Some(right), None, _) => self.function_of_two(name, left, right),
            ("date_add" | "datetime_add", Some(value), Some(amount), Some(unit), None) => {
                self.add_units(value, &amount, &unit).map(Some)
            }
            _ => Ok(None),
        }
    }
    fn function_of_one(&mut self, name: &str, value: Operand) -> Translated<Option<Sql>> {
        Ok(Some(match name {
            "-" => {
                let type_ = type_of(&value)?;
                let type_ = if type_.is_integer() { SqlType::WideInt } else { type_ };
                if !(type_.is_number() || type_ == SqlType::Interval) {
                    return Ok(None);
                }
                let value = self.typed(value, &type_)?;
                derive(&value, format!("(- {})", value.text), type_)
            }
            "string_downcase" => {
                let value = self.text(value)?;
                same_text(&value, format!("lower({}::text)", value.text))
            }
            "string_trim" => {
                let value = self.text(value)?;
                let spaces: String = ('\0'..='\u{3000}').filter(|c| c.is_whitespace()).collect();
                let spaces = self.push(Param::text(spaces));
                same_text(&value, format!("btrim({}::text, {spaces})", value.text))
            }
            "string_length" => {
                let count = ash::config::get().default_string_length_count;
                let value = self.text(value)?;
                return string_length(&value, count).map(Some);
            }
            "string_join" => return self.string_join(value, None).map(Some),
            "length" | "count_nils" => {
                let Operand::Sql(list) = value else { return Ok(None) };
                let item = item_of(&list)?;
                let count = format!("cardinality({})", list.text);
                let text = match name {
                    "length" => format!("{count}::bigint"),
                    _ => format!(
                        "({count} - cardinality(array_remove({}, NULL::{})))::bigint",
                        list.text,
                        item.type_.name()
                    ),
                };
                derive(&list, text, SqlType::Int)
            }
            "round" => return self.round(value, 0),
            "start_of_day" => {
                let type_ = type_of(&value)?;
                let value = self.typed(value, &type_)?;
                let text = match type_ {
                    SqlType::Utc => format!("date_trunc('day', {})", value.text),
                    SqlType::Date => format!("({})::timestamp", value.text),
                    _ => return Ok(None),
                };
                derive(&value, text, SqlType::Utc)
            }
            _ => return Ok(None),
        }))
    }
    fn function_of_two(
        &mut self,
        name: &str,
        left: Operand,
        right: Operand,
    ) -> Translated<Option<Sql>> {
        Ok(Some(match name {
            "contains" | "string_starts_with" | "string_ends_with" => {
                let (left, right) = (self.text(left)?, self.text(right)?);
                let fold = left.type_.is_ci() || right.type_.is_ci();
                let text = |sql: &Sql| match fold {
                    true => format!("lower({}::text)", sql.text),
                    false => format!("{}::text", sql.text),
                };
                let (string, part) = (text(&left), text(&right));
                let text = match name {
                    "contains" => format!("(strpos({string}, {part}) > 0)"),
                    "string_starts_with" => format!("starts_with({string}, {part})"),
                    _ => format!("(right({string}, char_length({part})) = {part})"),
                };
                combine(&left, &right, text)
            }
            "string_length" => {
                let Operand::Value(unit) = right else { return Ok(None) };
                let count = match unit.as_text() {
                    Some("codepoints") => LengthCount::Codepoints,
                    Some("bytes") => LengthCount::Bytes,
                    _ => LengthCount::Graphemes,
                };
                let left = self.text(left)?;
                return string_length(&left, count).map(Some);
            }
            "string_join" => {
                let joiner = self.text(right)?;
                return self.string_join(left, Some(joiner)).map(Some);
            }
            "intersects" => {
                let (left, right) = self.comparable(left, right)?;
                item_of(&left)?;
                combine(&left, &right, format!("({} && {})", left.text, right.text))
            }
            "at" => {
                let (Operand::Sql(list), Operand::Value(Value::Int(index))) = (left, right) else {
                    return Ok(None);
                };
                let item = item_of(&list)?;
                let Ok(index) = i32::try_from(index) else { return Ok(None) };
                if index == i32::MAX {
                    return Err(format!("the index {index}"));
                }
                let position = self.push(Param::int(i64::from(index) + 1));
                let position = match index < 0 {
                    true => format!("cardinality({}) + {position}", list.text),
                    false => position,
                };
                let text = format!("({})[({position})::integer]", list.text);
                Sql { text, can_fail: list.can_fail, ..item }
            }
            "rem" => {
                let left = self.typed(left, &SqlType::WideInt)?;
                let right = self.typed(right, &SqlType::WideInt)?;
                let text = format!("({} % {})", left.text, right.text);
                let sql = Sql { type_: SqlType::WideInt, ..combine(&left, &right, text) };
                sql.can_fail(true)
            }
            "round" => {
                let Operand::Value(Value::Int(digits)) = right else { return Ok(None) };
                let Ok(digits) = i32::try_from(digits) else { return Ok(None) };
                return self.round(left, digits);
            }
            "date_add" if type_of(&left)? == SqlType::Date => {
                self.shift(left, SqlType::Date, right, false)?
            }
            "datetime_add" => {
                let datetime = self.in_seconds(left)?;
                let type_ = datetime.type_.clone();
                self.shift(datetime.into(), type_, right, false)?
            }
            _ => return Ok(None),
        }))
    }

    /// `date_add(date, amount, unit)` and `datetime_add(datetime, amount, unit)`
    fn add_units(&mut self, value: Operand, amount: &Operand, unit: &Operand) -> Translated<Sql> {
        let (Operand::Value(Value::Int(amount)), Operand::Value(unit)) = (amount, unit) else {
            return Err("adding an amount of time that depends on the record".into());
        };
        let duration = i64::try_from(*amount)
            .ok()
            .and_then(|amount| Duration::of(amount, unit.as_text()?))
            .ok_or_else(|| format!("adding {amount} {unit}"))?;
        let duration = Value::from(duration);
        if type_of(&value)? != SqlType::Date {
            let datetime = self.in_seconds(value)?;
            let type_ = datetime.type_.clone();
            return self.shift(datetime.into(), type_, Operand::Value(duration), false);
        }
        // Units smaller than a day are added to the start of the day.
        let value = self.typed(value, &SqlType::Date)?;
        let interval = self.bind(&duration, &SqlType::Interval)?;
        let text = format!("({} + {})::date", value.text, interval.text);
        Ok(derive(&value, text, SqlType::Date).can_fail(true))
    }
    /// The argument of `datetime_add`, which is a `:datetime`: one without microseconds.
    fn in_seconds(&mut self, datetime: Operand) -> Translated<Sql> {
        let type_ = type_of(&datetime)?;
        if !matches!(type_, SqlType::Utc | SqlType::Naive) {
            return Err(format!("`datetime_add` for a {}", type_.name()));
        }
        let datetime = self.typed(datetime, &type_)?;
        Ok(derive(&datetime, format!("date_trunc('second', {})", datetime.text), type_))
    }
    fn round(&mut self, value: Operand, digits: i32) -> Translated<Option<Sql>> {
        let type_ = type_of(&value)?;
        let value = self.typed(value, &type_)?;
        Ok(match (&type_, digits) {
            (SqlType::Int | SqlType::WideInt, _) => Some(value),
            (SqlType::Decimal, _) => {
                let digits = self.push(Param::int(digits.into()));
                Some(derive(&value, format!("round({}, {digits}::integer)", value.text), type_))
            }
            // Floats are rounded by their exact value, which only matters behind the point.
            (SqlType::Float, 0) => {
                let decimal = self.to_decimal(value);
                let text = format!("round({})::double precision", decimal.text);
                Some(derive(&decimal, text, type_))
            }
            _ => None,
        })
    }
    fn string_join(&mut self, list: Operand, joiner: Option<Sql>) -> Translated<Sql> {
        let list = match list {
            Operand::Sql(list) => list,
            Operand::Value(_) => return Err("`string_join` of a list that is known".into()),
        };
        let is_ci = list.type_.is_ci() || joiner.as_ref().is_some_and(|sql| sql.type_.is_ci());
        if !item_of(&list)?.type_.is_text() {
            return Err(format!("`string_join` of a {}", list.type_.name()));
        }
        let (separator, nullable) = match &joiner {
            Some(joiner) => (joiner.text.clone(), joiner.nullable),
            None => (self.push(Param::text("")), false),
        };
        let text = format!("array_to_string({}::text[], {separator}::text)", list.text);
        let joined = derive(&list, text, SqlType::Text);
        let joined = Sql { nullable: nullable || joined.nullable, ..joined };
        Ok(if is_ci { joined.cast(SqlType::CiText) } else { joined })
    }

    /// `type(value, type, constraints)`, when the type does not change anything but the form.
    fn type_(
        &mut self,
        value: Operand,
        type_: TypeRef,
        constraints: Keyword,
    ) -> Translated<Operand> {
        let sql = match value {
            Operand::Sql(sql) if sql.type_ == SqlType::Unknown => {
                return self.known_as(sql, type_, constraints).map(Operand::Sql);
            }
            Operand::Sql(sql) => sql,
            // Only the type of a `nil` matters.
            Operand::Value(Value::Nil) => return Ok(Operand::Value(Value::Nil)),
            Operand::Value(value) => {
                let value = types::coerce(&type_, value, &constraints);
                let value = value.map_err(|_| format!("a value that is not a {type_}"))?;
                return Ok(Operand::Value(value));
            }
        };
        let storage = types::storage_type(&type_, &constraints);
        let refused = format!("a {} as {type_}", sql.type_.name());
        let target = SqlType::of_storage(&storage).ok_or_else(|| refused.clone())?;
        let is_same_type = sql.ash_type.as_ref().is_some_and(|(known, _)| *known == type_);
        let name = type_.name();
        let is_plain = matches!(
            name.strip_prefix("Ash.Type.").unwrap_or_default(),
            "Integer"
                | "Float"
                | "Decimal"
                | "String"
                | "CiString"
                | "Boolean"
                | "Date"
                | "DateTime"
                | "UtcDatetime"
                | "UtcDatetimeUsec"
                | "NaiveDatetime"
                | "Duration"
                | "Atom"
        );
        let has_casing = constraints.get("casing").is_some_and(|casing| !casing.is_nil());
        if !is_same_type && !is_plain || has_casing && !is_same_type {
            return Err(refused);
        }
        // An atom becomes a text, but a text does not become an atom.
        let false_text = match FalseText::of(&type_, &constraints) {
            FalseText::Atom => sql.false_text,
            other => other,
        };
        // As this type, all of its values are texts of the same kind.
        let sql = Sql { mixed_case: false, ..sql };
        let ash_type = Some((type_, constraints));
        let sql = match (&sql.type_, &target) {
            (SqlType::Utc, SqlType::Utc) if storage == StorageType::UtcDatetime => {
                derive(&sql, format!("date_trunc('second', {})", sql.text), SqlType::Utc)
            }
            (from, to) if from == to => sql,
            (SqlType::WideInt, SqlType::Int) => sql,
            (from, SqlType::Float) if from.is_integer() => self.convert(sql, &target)?,
            (from, SqlType::Decimal) if from.is_number() => self.convert(sql, &target)?,
            (from, to) if from.is_text() && to.is_text() => self.convert(sql, &target)?,
            _ => return Err(refused),
        };
        Ok(Sql { ash_type, false_text, ..sql }.into())
    }

    /// A fragment of SQL as the type that somebody says it has. PostgreSQL casts it.
    pub(super) fn known_as(
        &mut self,
        sql: Sql,
        type_: TypeRef,
        constraints: Keyword,
    ) -> Translated<Sql> {
        let storage = types::storage_type(&type_, &constraints);
        let target =
            SqlType::of_storage(&storage).ok_or_else(|| format!("a fragment of SQL as {type_}"))?;
        let mut sql = sql.cast(target);
        if matches!(storage, StorageType::UtcDatetime | StorageType::NaiveDatetime) {
            sql.text = format!("date_trunc('second', {})", sql.text);
        }
        Ok(sql.stored_as((type_, constraints)))
    }

    /// `value[:key][0]`. The value at a path has the type that the type of the container declares.
    /// Without one it is JSON, which can only be compared for equality.
    fn get_path(&mut self, value: &Expr, path: &Expr) -> Translated<Operand> {
        let Expr::Ref(reference) = value else {
            return Err("a path into something else than an attribute".into());
        };
        let RefField::Attribute(attribute) = &reference.field else {
            return Err("a path into something else than an attribute".into());
        };
        let row = self.row(&reference.relationship_path)?;
        let attribute = row.own(attribute)?;
        let type_ = column_type(attribute)?;
        if type_ != SqlType::Json {
            return Err(format!("a path into a {}", type_.name()));
        }
        let Some(Value::List(path)) = path.to_value() else {
            return Err("a path that depends on the record".into());
        };
        let Some((last, path)) = path.split_last() else { return Err("an empty path".into()) };

        let mut walk = Walk {
            text: format!("{}{}::jsonb", row.prefix, quote(&attribute.source)),
            type_: Some((attribute.type_.clone(), attribute.constraints.clone())),
        };
        for segment in path {
            if !self.walk(&mut walk, segment, "->")? {
                return Ok(Operand::Value(Value::Nil));
            }
        }
        let Some((type_, constraints)) = step(walk.type_.clone(), last)?.1 else {
            return self.json_at(walk, last);
        };
        let target = SqlType::of_storage(&types::storage_type(&type_, &constraints))
            .filter(|type_| {
                !matches!(type_, SqlType::Array(_) | SqlType::Bytes | SqlType::Interval)
            })
            .ok_or_else(|| format!("a value of the type {type_} in a map"))?;
        let value = match target {
            SqlType::Json => self.json_at(walk, last)?,
            // Where the type tells what is there, its text is read as this type.
            target => {
                if !self.walk(&mut walk, last, "->>")? {
                    return Ok(Operand::Value(Value::Nil));
                }
                let text = Sql::new(walk.text, SqlType::Text);
                match target {
                    SqlType::Text => text.into(),
                    target => {
                        let is_text = target.is_text();
                        text.cast(target).can_fail(!is_text).into()
                    }
                }
            }
        };
        Ok(match value {
            Operand::Sql(sql) => sql.stored_as((type_, constraints)).into(),
            value => value,
        })
    }
    /// The JSON at the last segment of a path.
    fn json_at(&mut self, mut walk: Walk, last: &Value) -> Translated<Operand> {
        if !self.walk(&mut walk, last, "->")? {
            return Ok(Operand::Value(Value::Nil));
        }
        let text = format!("NULLIF({}, 'null'::jsonb)", walk.text);
        Ok(Sql::new(text, SqlType::Json).into())
    }
    /// Follows a segment of a path. `false` when there can not be anything.
    fn walk(&mut self, walk: &mut Walk, segment: &Value, operator: &str) -> Translated<bool> {
        let is_untyped = walk.type_.is_none();
        let (key, type_) = step(walk.type_.take(), segment)?;
        walk.type_ = type_;
        // A key finds nothing in a list, and an index nothing in a map, but Ash does not know what is
        // in something else.
        let (kinds, key, is_index) = match key {
            Segment::Key(key) if key.contains('\0') => return Ok(false),
            Segment::Key(key) => ("'object', 'null'", self.push(Param::text(key)), false),
            Segment::Index(index) => {
                // No list is longer than that.
                let index = index.clamp((-i32::MAX).into(), i32::MAX.into());
                let index = self.push(Param::int(i64::try_from(index).unwrap_or_default()));
                ("'array', 'object', 'null'", format!("{index}::integer"), true)
            }
        };
        let container = &walk.text;
        let mut text = format!("({container} {operator} {key})");
        if is_untyped {
            // PostgreSQL finds something that is not in a list at its index 0.
            if is_index {
                text = format!("(CASE jsonb_typeof({container}) WHEN 'array' THEN {text} END)");
            }
            let kind = format!("COALESCE(jsonb_typeof({container}), 'null')");
            self.known.push(Sql::bool(format!("({kind} IN ({kinds}))")).not_null());
        }
        walk.text = text;
        Ok(true)
    }
}

/// How far a path was followed.
#[derive(Clone)]
struct Walk {
    text: String,
    type_: Option<AshType>,
}

/// The result of a function of one expression.
fn derive(sql: &Sql, text: String, type_: SqlType) -> Sql {
    Sql { nullable: sql.nullable, can_fail: sql.can_fail, ..Sql::new(text, type_) }
}
/// A text that is case insensitive when the one that it was made from is.
fn same_text(sql: &Sql, text: String) -> Sql {
    let text = derive(sql, text, SqlType::Text);
    if sql.type_.is_ci() { text.cast(SqlType::CiText) } else { text }
}
fn string_length(value: &Sql, count: LengthCount) -> Translated<Sql> {
    let function = match count {
        LengthCount::Codepoints => "char_length",
        LengthCount::Bytes => "octet_length",
        LengthCount::Graphemes => return Err("the number of graphemes of a string".into()),
    };
    Ok(derive(value, format!("{function}({}::text)::bigint", value.text), SqlType::Int))
}

type AshType = (TypeRef, Keyword);
/// What a segment of a path looks up.
enum Segment {
    Key(String),
    Index(i128),
}
/// A segment of a path as it is stored, and the type of what is there.
fn step(container: Option<AshType>, segment: &Value) -> Translated<(Segment, Option<AshType>)> {
    let segment = match (segment, segment.as_text()) {
        (Value::Int(index), _) => Segment::Index(*index),
        (_, Some(key)) => Segment::Key(key.to_owned()),
        _ => return Err(format!("a path with a {}", segment.kind())),
    };
    let Some((type_, constraints)) = container else { return Ok((segment, None)) };
    let (type_, constraints) = new_type::unwrap(&type_, &constraints);
    if let Some(inner) = type_.array_inner() {
        return match segment {
            Segment::Key(key) => Err(format!("the key {key} of a list")),
            index => {
                let type_ = (inner.clone(), types::item_constraints(&constraints).clone());
                Ok((index, Some(type_)))
            }
        };
    }
    let is_map = matches!(&*type_.name(), "Ash.Type.Map" | "Ash.Type.Struct");
    let embedded = type_.module().and_then(|module| module.embedded_resource());
    if !is_map && embedded.is_none() {
        return Err(format!("a path into {type_}"));
    }
    let Segment::Key(key) = segment else {
        // A map has no such key when it was stored.
        return if is_map { Ok((segment, None)) } else { Err(format!("an index of {type_}")) };
    };
    if let Some(resource) = embedded {
        let attribute = ash::Atom::existing(&key).and_then(|name| resource.attribute(name));
        let attribute = attribute.ok_or_else(|| format!("`{key}`, which {type_} does not have"))?;
        let type_ = (attribute.type_.clone(), attribute.constraints.clone());
        return Ok((Segment::Key(attribute.source.to_string()), Some(type_)));
    }
    let Some(fields) = constraints.get_keyword("fields") else {
        return Ok((Segment::Key(key), None));
    };
    let field = fields.iter().find(|(name, _)| name.as_str() == key);
    let config = field.and_then(|(_, config)| config.as_keyword());
    let config = config.ok_or_else(|| format!("`{key}`, which {type_} does not have"))?;
    let type_ = config.get("type").and_then(Value::as_type).cloned();
    let constraints = config.get_keyword("constraints").cloned().unwrap_or_default();
    Ok((Segment::Key(key), type_.map(|type_| (type_, constraints))))
}
