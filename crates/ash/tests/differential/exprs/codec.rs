//! Values and expressions as JSON, like `tools/differential/exprs/codec.exs` writes them.

use super::resources::{Compound, Friendship, Meta, Owner, Thing};
use super::special::{self, Coord, MoneyType, Special, Weight};
use ash::expr::{BoolOp, FunctionExpr, Operator, OperatorExpr, Ref, RefField, Template};
use ash::filter::{negate, optimized};
use ash::prelude::*;
use ash::types::AsType;
use ash::value::{Bounds, CiString, Duration, ForbiddenField, NotLoaded, NotLoadedType, Range};
use ash::value::{decimal, iso8601};
use serde_json::{Value as Json, json};
use std::sync::Arc;

pub fn resource(name: &str) -> Resource {
    match name {
        "Thing" => Thing.into(),
        "Owner" => Owner.into(),
        "Compound" => Compound.into(),
        "Friendship" => Friendship.into(),
        "Special" => Special.into(),
        name => panic!("unknown resource {name}"),
    }
}
fn atoms(json: &Json) -> Vec<Atom> {
    json.as_array().unwrap().iter().map(|name| Atom::new(name.as_str().unwrap())).collect()
}

// Decoding

pub fn value(json: &Json) -> Value {
    fn without_containers(expr: Expr) -> Value {
        match expr {
            Expr::List(items) => Value::list(items.into_iter().map(without_containers)),
            Expr::Tuple(items) => Value::tuple(items.into_iter().map(without_containers)),
            Expr::Map(items) => {
                let pair = |(k, v)| (without_containers(k), without_containers(v));
                Value::map(items.into_iter().map(pair).collect())
            }
            expr => Value::expr(expr),
        }
    }
    without_containers(expr(json))
}
pub fn values(json: &Json) -> Vec<Value> {
    json.as_array().unwrap().iter().map(value).collect()
}
pub fn exprs(json: &Json) -> Vec<Expr> {
    json.as_array().unwrap().iter().map(expr).collect()
}
/// An expression as `expr!` makes it.
pub fn expr(json: &Json) -> Expr {
    match json {
        Json::Null => Value::Nil.into(),
        Json::Bool(value) => (*value).into(),
        Json::Number(number) => number.as_i64().unwrap().into(),
        Json::String(text) => text.into(),
        Json::Array(items) => {
            let items = Expr::List(items.iter().map(expr).collect());
            items.to_value().map(Expr::Value).unwrap_or(items)
        }
        Json::Object(object) => {
            let (tag, content) = object.iter().next().unwrap();
            tagged(tag, content)
        }
    }
}
fn tagged(tag: &str, json: &Json) -> Expr {
    let text = || json.as_str().unwrap();
    let parts = || json.as_array().unwrap();
    let template_path = || values(json);
    let literal: Value = match tag {
        "i" => text().parse::<i128>().unwrap().into(),
        "f" => text().parse::<f64>().unwrap().into(),
        "d" => Value::decimal(decimal::parse(text()).unwrap()),
        "a" => Atom::new(text()).into(),
        "ci" => CiString::new(text()).into(),
        "date" => iso8601::parse_date(text()).unwrap().into(),
        "time" => iso8601::parse_time(text()).unwrap().into(),
        "ndt" => iso8601::parse_naive_datetime(text()).unwrap().into(),
        "dt" => iso8601::parse_datetime(text()).unwrap().into(),
        "dur" => {
            let unit = |index: usize| parts()[index].as_i64().unwrap();
            Duration {
                year: unit(0),
                month: unit(1),
                week: unit(2),
                day: unit(3),
                hour: unit(4),
                minute: unit(5),
                second: unit(6),
                microsecond: (unit(7), unit(8) as u8),
            }
            .into()
        }
        "t" => {
            let items = Expr::Tuple(parts().iter().map(expr).collect());
            return items.to_value().map(Expr::Value).unwrap_or(items);
        }
        "m" => {
            let pairs = parts().iter().map(|pair| (expr(&pair[0]), expr(&pair[1]))).collect();
            let map = Expr::Map(pairs);
            return map.to_value().map(Expr::Value).unwrap_or(map);
        }
        "kw" => Value::keyword(
            parts()
                .iter()
                .map(|pair| (Atom::new(pair[0].as_str().unwrap()), value(&pair[1])))
                .collect(),
        ),
        "bin" => {
            let hex = text().as_bytes().chunks(2);
            let byte = |pair: &[u8]| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16);
            Value::binary(hex.map(|pair| byte(pair).unwrap()).collect::<Vec<u8>>())
        }
        "type" => type_named(json).into(),
        "union" => Value::union(parts()[0].as_str().unwrap(), value(&parts()[1])),
        "range" => {
            let bounds = match parts()[2].as_str().unwrap() {
                "[)" => Bounds::IncludeLower,
                "[]" => Bounds::Inclusive,
                "(]" => Bounds::IncludeUpper,
                _ => Bounds::Exclusive,
            };
            let bound = |index: usize| value(&parts()[index]).into_option();
            Range { lower: bound(0), upper: bound(1), bounds, empty: false }.into()
        }
        "meta" => Record::build(Meta, fields(json)).into(),
        "not_loaded" => Value::NotLoaded(Arc::new(NotLoaded {
            field: Atom::new(text()),
            kind: NotLoadedType::Attribute,
            resource: None,
        })),
        "forbidden" => Value::ForbiddenField(Arc::new(ForbiddenField {
            field: Atom::new(text()),
            kind: NotLoadedType::Attribute,
            original_value: Value::Nil,
        })),
        "record" => record(json).into(),
        "money" => special::money(value(&parts()[0]), value(&parts()[1])),
        "mod" => Value::atom(text()),
        "fn" => {
            special::function(parts()[0].as_str().unwrap(), parts()[1].as_u64().unwrap() as usize)
        }
        "mfa" => special::applied(parts()[0].as_str().unwrap(), values(&parts()[1])),
        _ => {
            return match (tag, json.as_array().map(Vec::as_slice)) {
                ("ref", Some([path, name])) => {
                    Expr::reference(Ref::new(name.as_str().unwrap().into(), atoms(path)))
                }
                ("call", Some([name, args, rest @ ..])) => {
                    let path = rest.first().map(atoms).unwrap_or_default();
                    let path: Vec<&str> = path.iter().map(Atom::as_str).collect();
                    ash::__private::call(&path, name.as_str().unwrap(), exprs(args), None)
                }
                ("op", Some([name, left, right])) => {
                    Expr::op(name.as_str().unwrap(), expr(left), expr(right))
                }
                ("and", Some([left, right])) => optimized(BoolOp::And, expr(left), expr(right)),
                ("or", Some([left, right])) => optimized(BoolOp::Or, expr(left), expr(right)),
                ("not", _) => negate(expr(json)),
                ("exists", Some([path, inner, rest @ ..])) => {
                    let at_path = rest.first().map(atoms).unwrap_or_default();
                    ash::__private::exists(at_path, atoms(path), None, expr(inner))
                }
                ("exists_in", Some([name, inner])) => {
                    let resource = resource(name.as_str().unwrap()).into();
                    ash::__private::exists(vec![], vec![], Some(resource), expr(inner))
                }
                ("parent", _) => Expr::parent(expr(json)),
                ("upsert_conflict", _) => Expr::upsert_conflict(text()),
                ("if", Some([condition, then])) => {
                    Expr::call("if", vec![expr(condition), expr(then), Value::Nil.into()])
                }
                ("if", Some(args)) => Expr::call("if", args.iter().map(expr).collect()),
                ("get", Some([inner, path])) => ash::__private::get_path(expr(inner), exprs(path)),
                ("actor", _) => Expr::Template(Template::Actor(template_path())),
                ("context", _) => Expr::Template(Template::Context(template_path())),
                ("arg", _) => Expr::arg(text()),
                ("tenant", _) => Expr::Template(Template::Tenant),
                ("tref", Some([path, name])) => Expr::Template(Template::Ref {
                    path: atoms(path).into_iter().map(Expr::from).collect(),
                    name: Arc::new(Atom::new(name.as_str().unwrap()).into()),
                }),
                (tag, _) => panic!("unknown tag {tag}"),
            };
        }
    };
    Expr::Value(literal)
}
pub fn type_named(json: &Json) -> TypeRef {
    match json {
        Json::Array(inner) => TypeRef::array(type_named(&inner[0])),
        name => match name.as_str().unwrap() {
            "Elixir.Diff.MoneyType" => MoneyType::type_ref(),
            "Elixir.Diff.Coord" => Coord::type_ref(),
            "Elixir.Diff.Weight" => Weight::type_ref(),
            name => TypeRef::from(name),
        },
    }
}
fn fields(json: &Json) -> Map {
    json.as_object().unwrap().iter().map(|(name, json)| (Atom::new(name), value(json))).collect()
}
/// `[resource, fields]`
pub fn record(json: &Json) -> Record {
    Record::build(resource(json[0].as_str().unwrap()), fields(&json[1]))
}

// Encoding

pub fn encode(value: &Value) -> Json {
    match value {
        Value::Nil => Json::Null,
        Value::Bool(value) => json!(value),
        Value::Int(int) if int.unsigned_abs() > 9_007_199_254_740_991 => {
            json!({"i": int.to_string()})
        }
        Value::Int(int) => json!(*int as i64),
        Value::Float(_) => json!({"f": format!("{value:?}")}),
        Value::Decimal(decimal) => json!({"d": decimal::to_string(decimal)}),
        Value::Atom(name) => json!({"a": name.as_str()}),
        Value::Str(text) => json!(&**text),
        Value::Binary(bytes) => match std::str::from_utf8(bytes) {
            Ok(text) => json!(text),
            Err(_) => json!({"bin": bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()}),
        },
        Value::CiString(text) => json!({"ci": text.as_str()}),
        Value::Date(_) => json!({"date": value.to_string()}),
        Value::Time(_) => json!({"time": value.to_string()}),
        Value::NaiveDateTime(_) => json!({"ndt": value.to_string().replace(' ', "T")}),
        Value::DateTime(_) => json!({"dt": value.to_string().replace(' ', "T")}),
        Value::Duration(d) => json!({"dur": [
            d.year, d.month, d.week, d.day, d.hour, d.minute, d.second, d.microsecond.0,
            d.microsecond.1,
        ]}),
        Value::List(_) if !value.as_list().unwrap().is_empty() && value.to_keyword().is_some() => {
            encode(&value.to_keyword().unwrap().into())
        }
        Value::List(items) => items.iter().map(encode).collect(),
        Value::Tuple(items) => json!({"t": items.iter().map(encode).collect::<Json>()}),
        Value::Map(map) => {
            json!({"m": sorted(map.iter().map(|(key, value)| json!([encode(key), encode(value)])))})
        }
        Value::Keyword(keyword) if keyword.is_empty() => json!([]),
        Value::Keyword(keyword) => {
            let pair = |(key, value): &(Atom, Value)| json!([key.as_str(), encode(value)]);
            json!({"kw": keyword.iter().map(pair).collect::<Json>()})
        }
        Value::Record(record) if record.resource.is_embedded() => {
            let field = |name: &str| (name.to_owned(), encode(&record[name]));
            json!({"meta": Json::Object(["label", "rank", "hidden"].map(field).into_iter().collect())})
        }
        Value::Record(record) => {
            json!({"key": [format!("{:?}", record.resource), encode(&record.primary_key().into())]})
        }
        Value::Union(union) => json!({"union": [union.type_name.as_str(), encode(&union.value)]}),
        Value::Range(range) if range.empty => json!({"range": "empty"}),
        Value::Range(range) => {
            let bound = |bound: &Option<Value>| bound.as_ref().map_or(Json::Null, encode);
            json!({"range": [bound(&range.lower), bound(&range.upper), range.bounds.as_str()]})
        }
        Value::Struct(money) if money.name == "Diff.Money" => {
            json!({"money": [encode(&money["currency"]), encode(&money["amount"])]})
        }
        Value::Function(function) => {
            let (kind, name) = function.name.rsplit_once('.').unwrap_or(("fn", &function.name));
            let name = name.rsplit(':').next().unwrap();
            match kind {
                "mfa" => json!({"mfa": [name, "args"]}),
                _ => json!({"fn": [name, function.arity]}),
            }
        }
        Value::Type(type_) => json!({"type": type_name(type_)}),
        Value::Expr(expr) => encode_expr(expr),
        Value::NotLoaded(field) => json!({"not_loaded": field.field.as_str()}),
        Value::ForbiddenField(field) => json!({"forbidden": field.field.as_str()}),
        other => json!({"struct": [other.kind(), format!("{other:?}")]}),
    }
}
pub fn type_name(type_: &TypeRef) -> Json {
    match type_.array_inner() {
        Some(inner) => json!([type_name(inner)]),
        None => match type_.module().and_then(ash::types::registry::short_name) {
            Some(name) => json!(name.as_str()),
            None => json!(type_.to_string()),
        },
    }
}
fn names(path: &[Atom]) -> Json {
    path.iter().map(Atom::as_str).collect()
}
pub fn encode_ref(reference: &Ref) -> Json {
    let path = names(&reference.relationship_path);
    let name = reference.name();
    let (name, input) = (name.as_str(), reference.input);
    match &reference.field {
        RefField::Name(_) => json!({"ref": [path, name]}),
        RefField::Attribute(_) => json!({"field": [path, name, input]}),
        RefField::Calculation(calculation) => {
            let args = encode(&calculation.context.arguments.clone().into());
            json!({"calculation": [path, calculation.name.to_string(), args, input]})
        }
        RefField::Aggregate(aggregate) => {
            json!({"aggregate": [path, aggregate.name.to_string(), input]})
        }
    }
}
pub fn encode_expr(expr: &Expr) -> Json {
    match expr {
        Expr::Value(value) => encode(value),
        Expr::Ref(reference) => encode_ref(reference),
        Expr::Call(call) if call.operator => {
            let [left, right] = &call.args[..] else { panic!("operators are binary") };
            json!({"op": [call.name.as_str(), encode_expr(left), encode_expr(right)]})
        }
        Expr::Call(call) => {
            json!({"call": [call.name.as_str(), encode_all(&call.args), names(&call.relationship_path)]})
        }
        Expr::Bool(op, left, right) => {
            let name = if *op == BoolOp::And { "and" } else { "or" };
            json!({name: [encode_expr(left), encode_expr(right)]})
        }
        Expr::Not(inner) => json!({"not": encode_expr(inner)}),
        Expr::Op(op) => encode_operator(op),
        Expr::Function(call) => encode_function(call),
        Expr::Exists(exists) => match &exists.resource {
            Some(resource) => {
                json!({"exists_in": [format!("{:?}", resource.get()), encode_expr(&exists.expr)]})
            }
            None if exists.at_path.is_empty() => {
                json!({"exists": [names(&exists.path), encode_expr(&exists.expr)]})
            }
            None => {
                let at_path = names(&exists.at_path);
                json!({"exists": [names(&exists.path), encode_expr(&exists.expr), at_path]})
            }
        },
        Expr::Parent(inner) => json!({"parent": encode_expr(inner)}),
        Expr::UpsertConflict(field) => json!({"upsert_conflict": field.name().as_str()}),
        Expr::Custom(custom) => {
            let simple = match &custom.simple_expression {
                Some(simple) => json!({"t": [{"a": "ok"}, encode_expr(simple)]}),
                None => json!({"a": "unknown"}),
            };
            json!({"custom": [encode_all(&custom.arguments), encode_expr(&custom.expression), simple]})
        }
        Expr::List(items) => encode_all(items),
        Expr::Tuple(items) => json!({"t": encode_all(items)}),
        Expr::Map(items) => {
            let pair = |(key, value): &(Expr, Expr)| json!([encode_expr(key), encode_expr(value)]);
            json!({"m": sorted(items.iter().map(pair))})
        }
        Expr::Template(template) => match template {
            Template::Actor(path) => json!({"actor": path.iter().map(encode).collect::<Json>()}),
            Template::Context(path) => {
                json!({"context": path.iter().map(encode).collect::<Json>()})
            }
            Template::Arg(name) => json!({"arg": name.as_str()}),
            Template::Tenant => json!({"tenant": true}),
            other => json!({"template": format!("{other:?}")}),
        },
    }
}
pub fn encode_all(exprs: &[Expr]) -> Json {
    exprs.iter().map(encode_expr).collect()
}
/// The right side of `in` is a set when the left side is a field.
fn encode_operator(op: &OperatorExpr) -> Json {
    let right = match (op.op, &op.left, &op.right) {
        (Operator::In, Expr::Ref(_), Expr::Value(Value::List(items))) => {
            sorted(items.iter().map(encode))
        }
        (Operator::In, Expr::Ref(_), Expr::List(items)) => sorted(items.iter().map(encode_expr)),
        _ => encode_expr(&op.right),
    };
    json!({"operator": [op.op.symbol(), encode_expr(&op.left), right]})
}
fn encode_function(call: &FunctionExpr) -> Json {
    json!({"function": [call.func.name().as_str(), encode_all(&call.args)]})
}

/// The members of something without an order.
pub fn sorted(items: impl Iterator<Item = Json>) -> Json {
    let mut items: Vec<Json> = items.collect();
    items.sort_by_cached_key(canonical);
    Json::Array(items)
}
/// [`sorted`] without duplicates.
pub fn set(items: impl Iterator<Item = Json>) -> Json {
    let Json::Array(mut items) = sorted(items) else { unreachable!() };
    items.dedup();
    Json::Array(items)
}
/// JSON with sorted keys.
fn canonical(json: &Json) -> String {
    match json {
        Json::Object(object) => {
            let mut fields: Vec<(&String, &Json)> = object.iter().collect();
            fields.sort_by_key(|(name, _)| *name);
            let field =
                |(name, value): (&String, &Json)| format!("{}:{}", json!(name), canonical(value));
            format!("{{{}}}", fields.into_iter().map(field).collect::<Vec<_>>().join(","))
        }
        Json::Array(items) => {
            format!("[{}]", items.iter().map(canonical).collect::<Vec<_>>().join(","))
        }
        other => other.to_string(),
    }
}

// Errors

pub fn errors(error: &AshError) -> Json {
    json!({"error": error.leaves().into_iter().map(encode_error).collect::<Json>()})
}
fn encode_error(error: &AshError) -> Json {
    let mut fields = serde_json::Map::new();
    fields.insert("kind".into(), json!(error.kind().name()));
    fields.insert("class".into(), json!(error.class().as_str()));
    fields.insert("message".into(), json!(error.message_text()));
    if let Some(field) = error.get("field").filter(|field| !field.is_nil()) {
        fields.insert("field".into(), json!(field.to_string()));
    }
    if !error.path().is_empty() {
        fields.insert("path".into(), error.path().iter().map(encode).collect());
    }
    Json::Object(fields)
}
