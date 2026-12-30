//! What this crate does with the inputs, like `run.exs`.

use super::codec::{decode, decode_keyword, encode, errors};
use super::definitions;
use ash::error::TypeError;
use ash::expr::Expr;
use ash::types::{self, Atomic, StorageStability, StorageType};
use ash::value::decimal;
use ash::{Keyword, TypeRef, Value, comparable};
use bigdecimal::BigDecimal;
use serde_json::{Map as Object, Value as Json, json};
use std::cell::Cell;
use std::cmp::Ordering;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Once;

thread_local! {
    static CATCHING: Cell<bool> = const { Cell::new(false) };
}
/// Panics count as errors that were raised.
pub fn safe<T>(f: impl FnOnce() -> T) -> Result<T, Json> {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let print = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if !CATCHING.get() {
                print(info);
            }
        }));
    });
    let outer = CATCHING.replace(true);
    let result = catch_unwind(AssertUnwindSafe(f));
    CATCHING.set(outer);
    result.map_err(|panic| {
        let text = panic.downcast_ref::<String>().cloned();
        let text = text.or_else(|| panic.downcast_ref::<&str>().map(|text| (*text).to_owned()));
        json!({ "raise": text })
    })
}
type Outcome = Result<Value, Json>;
fn outcome(f: impl FnOnce() -> Result<Value, TypeError>) -> Outcome {
    safe(f)?.map_err(|error| json!({ "error": errors(error) }))
}
fn out(outcome: &Outcome) -> Json {
    outcome.as_ref().map_or_else(Json::clone, encode)
}

pub fn type_of(spec: &Json) -> TypeRef {
    match spec {
        Json::Array(parts) => TypeRef::array(type_of(&parts[1])),
        name => definitions::type_named(name.as_str().unwrap()).unwrap(),
    }
}

pub fn group(input: &Json) -> Json {
    if let Some(values) = input.get("compare") {
        return json!({ "compare": compare_all(values) });
    }
    if let Some(pairs) = input.get("decimal") {
        let pairs = pairs.as_array().unwrap().iter();
        return json!({ "decimal": pairs.map(decimals).collect::<Vec<_>>() });
    }
    let type_ = type_of(&input["type"]);
    let constraints = match &input["constraints"] {
        Json::Array(_) => Keyword::new(),
        constraints => decode_keyword(&constraints["kw"]),
    };
    let constraints = match safe(|| types::init(&type_, constraints)) {
        Ok(Ok(constraints)) => constraints,
        Ok(Err(error)) => return json!({ "invalid": error.message_text() }),
        Err(panic) => return json!({ "invalid": panic }),
    };
    let list = |name: &str| input[name].as_array().cloned().unwrap_or_default();
    let raw: Vec<Value> = list("values").iter().map(decode).collect();
    let mut checked = vec![];
    let mut results = vec![];
    for input in &raw {
        let (outcome, result) = value(&type_, input, &constraints);
        checked.push(outcome);
        results.push(result);
    }
    let pairs: Vec<Json> = list("pairs")
        .iter()
        .map(|pair| {
            let (left, right) = (index(&pair[0]), index(&pair[1]));
            match (&checked[left], &checked[right]) {
                (Ok(a), Ok(b)) => compare_pair(&type_, a, b, &raw[right], &constraints),
                _ => Json::Null,
            }
        })
        .collect();
    let atomics: Vec<Json> =
        list("atomics").iter().map(|value| atomic(&type_, value, &constraints)).collect();
    json!({
        "init": encode(&constraints.clone().into()),
        "info": info(&type_, &constraints),
        "values": results,
        "pairs": pairs,
        "atomics": atomics,
    })
}
pub fn index(value: &Json) -> usize {
    value.as_u64().unwrap() as usize
}

fn value(type_: &TypeRef, value: &Value, constraints: &Keyword) -> (Outcome, Json) {
    let c = constraints;
    let run = |f: fn(&TypeRef, Value, &Keyword) -> types::TypeResult, value: &Value| {
        outcome(|| f(type_, value.clone(), c))
    };
    let then = |outcome: &Outcome, f| outcome.clone().and_then(|value| run(f, &value));
    let cast = run(types::cast_input, value);
    let checked = then(&cast, types::apply_constraints);
    let mut results = vec![
        ("stored", run(types::cast_stored, value)),
        ("from_embedded", run(types::cast_from_embedded, value)),
        ("untrusted", run(types::cast_from_untrusted_embedded, value)),
        ("coerce", run(types::coerce, value)),
        ("raw_native", run(types::dump_to_native, value)),
        ("raw_embedded", run(types::dump_to_embedded, value)),
    ];
    if checked.as_ref().is_ok_and(|value| !value.is_nil()) {
        let native = then(&checked, types::dump_to_native);
        let embedded = then(&checked, types::dump_to_embedded);
        let json = embedded.clone().map(|value| Value::from(value.to_json()));
        results.push(("native_back", then(&native, types::cast_stored)));
        results.push(("embedded_back", then(&json, types::cast_from_embedded)));
        results.extend([("native", native), ("embedded", embedded), ("json", json)]);
    }
    let matches = |value: &Value| json!(types::matches_type(type_, value, constraints));
    let matches = [matches(value), checked.as_ref().map_or(Json::Null, matches)];
    results.extend([("cast", cast), ("checked", checked.clone())]);
    let mut out: Object<String, Json> =
        results.iter().map(|(name, result)| ((*name).to_owned(), self::out(result))).collect();
    out.insert("matches".into(), json!(matches));
    (checked, out.into())
}
fn compare_pair(
    type_: &TypeRef,
    left: &Value,
    right: &Value,
    raw: &Value,
    constraints: &Keyword,
) -> Json {
    let comparable = |value: &Value| {
        types::to_simple_equality_comparable(type_, value.clone()).unwrap_or(value.clone())
    };
    let handle = outcome(|| types::handle_change(type_, left, right.clone(), constraints));
    let prepare = outcome(|| types::prepare_change(type_, left, raw.clone(), constraints));
    json!({
        "equal": types::equal(type_, left, right, constraints),
        "comparable": comparable(left).loose_eq(&comparable(right)),
        "compare": match comparable::try_compare(left, right) {
            Ok(Ordering::Less) => json!("lt"),
            Ok(Ordering::Equal) => json!("eq"),
            Ok(Ordering::Greater) => json!("gt"),
            Err(_) => json!({ "raise": null }),
        },
        "handle": out(&handle),
        "prepare": out(&prepare),
    })
}
fn compare_all(values: &Json) -> Json {
    let values: Vec<Value> = values.as_array().unwrap().iter().map(decode).collect();
    let sign = |left, right| match comparable::try_compare(left, right) {
        Ok(Ordering::Less) => '<',
        Ok(Ordering::Equal) => '=',
        Ok(Ordering::Greater) => '>',
        Err(_) => '!',
    };
    let row = |left| values.iter().map(|right| sign(left, right)).collect::<String>();
    values.iter().map(row).collect()
}

fn info(type_: &TypeRef, constraints: &Keyword) -> Json {
    let stability = match types::storage_stability(type_, constraints) {
        StorageStability::Stable => "stable",
        StorageStability::Runtime => "runtime",
        StorageStability::Opaque => "opaque",
    };
    let parameter = types::type_parameter(type_, constraints)
        .map(|(type_, constraints)| json!([type_name(&type_), encode(&constraints.into())]));
    json!({
        "storage": storage(&types::storage_type(type_, constraints)),
        "describe": types::describe(type_, constraints),
        "embedded": types::embedded(type_),
        "composite": types::composite(type_, constraints),
        "simple_equality": types::simple_equality(type_),
        "comparable": types::simple_equality_comparable(type_),
        "stability": stability,
        "acts_as": types::acts_as(type_, constraints).map(|type_| type_name(&type_)),
        "can_load": types::can_load(type_, constraints),
        "cast_in_query": types::cast_in_query(type_, constraints),
        "parameter": parameter,
        "atomic": types::may_support_atomic_update(type_, constraints),
    })
}
fn type_name(type_: &TypeRef) -> String {
    match type_.array_inner() {
        Some(inner) => format!("[{}]", type_name(inner)),
        None => type_.name().to_string(),
    }
}
fn storage(type_: &StorageType) -> String {
    match type_ {
        StorageType::Array(inner) => format!("[{}]", storage(inner)),
        StorageType::Range(_) => "range".into(),
        StorageType::Custom(name) => name.to_string(),
        other => {
            let mut out = String::new();
            for c in format!("{other:?}").chars() {
                if c.is_uppercase() && !out.is_empty() {
                    out.push('_');
                }
                out.extend(c.to_lowercase());
            }
            out
        }
    }
}

fn atomic(type_: &TypeRef, expression: &Json, constraints: &Keyword) -> Json {
    fn parse(expression: &Json) -> Expr {
        match expression {
            Json::String(text) if text == "ref" => ash::expr!(other),
            Json::Object(object) if object.contains_key("list") => {
                Expr::from(object["list"].as_array().unwrap().iter().map(parse).collect::<Vec<_>>())
            }
            other => Expr::value(decode(other)),
        }
    }
    let expression = parse(expression);
    match safe(|| types::cast_atomic(type_, expression, constraints)) {
        Err(raised) => raised,
        Ok(Err(error)) => json!({ "error": errors(error) }),
        Ok(Ok(Atomic::NotAtomic(reason))) => json!({ "not_atomic": reason }),
        Ok(Ok(Atomic::Atomic(cast))) => match cast.to_value() {
            Some(value) => json!({ "value": encode(&value) }),
            None => {
                let checked =
                    safe(|| types::apply_atomic_constraints(type_, cast.clone(), constraints));
                let checked = match checked {
                    Ok(Ok(checked)) => shape(&checked),
                    Ok(Err(error)) => json!({ "error": errors(error) }),
                    Err(raised) => raised,
                };
                json!({ "cast": shape(&cast), "checked": checked })
            }
        },
    }
}

/// The function or operator, followed by its arguments.
fn shape(expression: &Expr) -> Json {
    let call = |name: &str, args: &[&Expr]| match (name, args) {
        ("error", [Expr::Value(Value::Atom(kind)), Expr::Value(options)]) => {
            let options = match options.to_keyword() {
                Some(options) => ash::Map::from(options).into(),
                None => options.clone(),
            };
            json!(["error", kind.rsplit('.').next(), encode(&options)])
        }
        (name, args) => {
            Some(json!(name)).into_iter().chain(args.iter().map(|arg| shape(arg))).collect()
        }
    };
    match expression {
        Expr::Value(value) => encode(value),
        Expr::Ref(_) => json!("ref"),
        Expr::Call(it) => call(&it.name, &it.args.iter().collect::<Vec<_>>()),
        Expr::Op(it) => call(it.op.symbol(), &[&it.left, &it.right]),
        Expr::Function(it) => call(&it.func.name(), &it.args.iter().collect::<Vec<_>>()),
        Expr::Not(inner) => call("not", &[&**inner]),
        Expr::List(items) => call("list", &items.iter().collect::<Vec<_>>()),
        other => json!(format!("{other:?}")),
    }
}
fn decimals(pair: &Json) -> Json {
    let parse = |value: &Json| match value {
        Json::String(text) => decimal::parse(text),
        value => decimal::from_number(&decode(value)),
    };
    let (left, right) = (parse(&pair[0]), parse(&pair[1]));
    let encode = |value: BigDecimal| encode(&Value::decimal(value));
    let encoded = |value: &Option<BigDecimal>| value.clone().map(encode);
    let operations = left.as_ref().zip(right.as_ref()).map(|(a, b)| {
        let (a_value, b_value) = (Value::decimal(a.clone()), Value::decimal(b.clone()));
        json!({
            "add": encode(decimal::add(a, b)),
            "sub": encode(decimal::subtract(a, b)),
            "mult": encode(decimal::multiply(a, b)),
            "div": decimal::divide(a, b).map_or(json!({ "raise": null }), encode),
            "compare": match comparable::compare(&a_value, &b_value) {
                Ordering::Less => "lt",
                Ordering::Equal => "eq",
                Ordering::Greater => "gt",
            },
        })
    });
    let text = left.as_ref().map(decimal::to_string);
    json!({
        "parsed": [encoded(&left), encoded(&right)],
        "text": text,
        "inspect": left.clone().map(|value| format!("{:?}", Value::decimal(value))),
        "operations": operations,
    })
}
