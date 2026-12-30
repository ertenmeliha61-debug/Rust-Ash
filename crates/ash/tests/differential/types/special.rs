//! `:module`, `:function`, `:file` and `:term`, whose values are not the same in both languages.
//! `special.exs` writes what upstream does.

use super::values::safe;
use ash::types::builtin::{register_function, register_module};
use ash::types::file::{File, Upload};
use ash::types::{self, TypeResult};
use ash::value::FunctionValue;
use ash::{Keyword, Map, TypeRef, Value};
use serde_json::{Value as Json, json};
use std::io::Cursor;
use std::path::{Path, PathBuf};

fn function(name: &str, arity: usize) -> Value {
    FunctionValue::new(name, arity, |_| Ok(Value::Nil)).into()
}
/// What Erlang writes as a term is written as it is.
fn plain(value: &Json) -> Json {
    match value {
        Json::Array(items) => items.iter().map(plain).collect(),
        Json::Object(object) => match object.get("stored") {
            Some(value) => plain(value),
            None => object.iter().map(|(key, value)| (key.clone(), plain(value))).collect(),
        },
        other => other.clone(),
    }
}
/// Upstream reads terms in the format of Erlang, which are binaries before they are read. Here the
/// two are the same.
fn is_comparable(type_: &Json, input: &Json, function: &str) -> bool {
    let type_ = type_.as_array().map_or(type_, |parts| &parts[1]);
    let items = input.as_array().map_or(std::slice::from_ref(input), Vec::as_slice);
    let reads = ["stored", "from_embedded"].contains(&function);
    // Terms with functions can be written, but not be read again.
    if type_ == "term" && (reads || function.ends_with("back")) {
        let is_term = |item: &Json| item.is_null() || item.get("stored").is_some();
        return !items.iter().any(|item| is_function(item.get("stored").unwrap_or(item)))
            && (!reads || !input.is_array() && items.iter().all(is_term));
    }
    if !["term", "function"].contains(&text(type_)) {
        return true;
    }
    items.iter().all(|item| match item.get("stored") {
        Some(_) => reads,
        None => !reads || item.is_null() || type_ == "function" && !is_function(item),
    })
}
fn is_function(input: &Json) -> bool {
    input.get("capture").is_some() || input.get("closure").is_some()
}
/// The arity of the functions that have a name.
fn arity(name: &str) -> usize {
    ["zero", "one", "two"].iter().position(|known| *known == name).unwrap()
}
fn path(name: &Json) -> PathBuf {
    std::env::temp_dir().join(text(name))
}
fn text(value: &Json) -> &str {
    value.as_str().unwrap()
}

fn decode(value: &Json) -> Value {
    let object = match value {
        Json::Array(items) => return Value::list(items.iter().map(decode)),
        Json::Object(object) if object.is_empty() => return Map::new().into(),
        Json::Object(object) => object,
        other => return other.clone().into(),
    };
    let (tag, value) = object.iter().next().unwrap();
    match tag.as_str() {
        "mod" | "atom" => Value::atom(text(value)),
        "name" => text(value).into(),
        "tuple" => Value::tuple(value.as_array().unwrap().iter().map(decode)),
        "capture" => function(&format!("Functions.{}", text(value)), arity(text(value))),
        "closure" => function("closure", value.as_u64().unwrap() as usize),
        "text" => format!("&Functions.{}", text(value)).into(),
        "path" => File::from_path(path(value)).into(),
        "upload" => Value::opaque(Upload {
            path: path(&value[0]),
            filename: text(&value[1]).into(),
            content_type: value[2].as_str().map(str::to_owned),
        }),
        // Values are kept as they are, not in the format of Erlang.
        "stored" => decode(value),
        "device" => File::from_reader(Cursor::new(text(value).to_owned())).into(),
        _ => {
            object.iter().map(|(key, value)| (key.as_str(), decode(value))).collect::<Map>().into()
        }
    }
}
fn encode(value: &Value) -> Json {
    match value {
        Value::Atom(name) if ["Greeter", "Thing", "Missing"].contains(&name.as_str()) => {
            json!({ "mod": name.as_str() })
        }
        Value::Atom(name) => json!({ "atom": name.as_str() }),
        Value::Str(name) if ["Greeter", "Thing", "Missing"].contains(&&**name) => {
            json!({ "name": &**name })
        }
        Value::Str(name) => match name.strip_prefix("&Functions.") {
            Some(name) => json!({ "text": name }),
            None => json!(&**name),
        },
        Value::Function(function) => match function.name.strip_prefix("Functions.") {
            Some(name) => json!({ "capture": name }),
            None => json!({ "closure": function.arity }),
        },
        Value::File(file) => {
            let path = file.path().map(|path| path.file_name().unwrap().to_owned());
            let contents = match file.read() {
                Ok(contents) => json!(String::from_utf8(contents).unwrap()),
                Err(_) => json!(false),
            };
            json!({ "file": [path.and_then(|path| path.into_string().ok()), file.filename(), file.content_type(), contents] })
        }
        Value::Opaque(_) => json!({ "other": "upload" }),
        Value::List(items) => items.iter().map(encode).collect(),
        Value::Tuple(items) => json!({ "tuple": items.iter().map(encode).collect::<Json>() }),
        Value::Map(map) => {
            let pairs: Json =
                map.iter().map(|(key, value)| json!([encode(key), encode(value)])).collect();
            json!({ "map": pairs })
        }
        other => other.to_json(),
    }
}

type Outcome = Result<Value, Json>;
fn run(f: impl FnOnce() -> TypeResult) -> Outcome {
    safe(f)?.map_err(|error| {
        let mut errors: Vec<String> = error
            .into_details()
            .into_iter()
            .map(|error| match error {
                Ok(detail) => {
                    let index = detail.vars.get("index").map(|index| format!("{index} "));
                    let texts = detail.vars.iter().map(|(name, v)| (format!("%{{{name}}}"), v));
                    texts
                        .fold(index.unwrap_or_default() + &detail.message, |text, (name, value)| {
                            text.replace(&name, &value.to_string())
                        })
                }
                Err(error) => error.message_text(),
            })
            .collect();
        errors.sort();
        json!({ "error": errors })
    })
}

fn results(type_: &TypeRef, value: &Value, constraints: &Keyword) -> Vec<(&'static str, Outcome)> {
    let c = constraints;
    let call = |f: fn(&TypeRef, Value, &Keyword) -> TypeResult, value: &Outcome| {
        let value = value.clone()?;
        run(|| f(type_, value, c))
    };
    let raw = Ok(value.clone());
    let cast = call(types::cast_input, &raw);
    let checked = call(types::apply_constraints, &cast);
    let native = call(types::dump_to_native, &checked);
    let embedded = call(types::dump_to_embedded, &checked);
    vec![
        ("cast", cast),
        ("checked", checked.clone()),
        ("stored", call(types::cast_stored, &raw)),
        ("from_embedded", call(types::cast_from_embedded, &raw)),
        ("untrusted", call(types::cast_from_untrusted_embedded, &raw)),
        ("coerce", call(types::coerce, &raw)),
        ("native", native.clone()),
        ("embedded", embedded.clone()),
        ("back", call(types::cast_stored, &native)),
        ("embedded_back", call(types::cast_from_embedded, &embedded)),
        ("equal", checked.map(|value| types::equal(type_, &value, &value, c).into())),
        ("matches", Ok(types::matches_type(type_, value, c).into())),
    ]
}
fn type_of(name: &Json) -> TypeRef {
    match name {
        Json::Array(parts) => TypeRef::array(type_of(&parts[1])),
        name => text(name).into(),
    }
}
fn constraints(value: &Json) -> Keyword {
    let mut out = Keyword::new();
    for pair in value["pairs"].as_array().into_iter().flatten() {
        let value = match &pair[1] {
            Json::Object(object) if object.contains_key("pairs") => constraints(&pair[1]).into(),
            value => decode(value),
        };
        out.put(text(&pair[0]), value);
    }
    out
}

#[test]
fn special_values() {
    crate::configure();
    register_module("Greeter", &["Greets"]);
    register_module("Thing", &["Shown"]);
    for name in ["zero", "one", "two"] {
        let Value::Function(function) = function(&format!("Functions.{name}"), arity(name)) else {
            unreachable!()
        };
        register_function(function);
    }
    std::fs::write(path(&json!("special.txt")), "special").unwrap();

    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/differential/types");
    let mut differences = 0;
    let mut compared = 0;
    let mut differ = |what: String, expected: &Json, actual: &Json| {
        compared += 1;
        if expected != actual {
            differences += 1;
            println!("{what}\n  {expected}\n  {actual}");
        }
    };
    for case in super::read(&dir.join("special.jsonl")) {
        for refused in case["refused"].as_array().into_iter().flatten() {
            let result =
                types::init(&type_of(&refused["type"]), constraints(&refused["constraints"]));
            let error = result.err().map_or(Json::Null, |error| json!(error.message_text()));
            differ(refused["constraints"].to_string(), &refused["error"], &error);
        }
        let Some(values) = case["values"].as_array() else { continue };
        let type_ = type_of(&case["type"]);
        let c = types::init(&type_, constraints(&case["constraints"])).unwrap();
        let name = format!("{} {}", case["type"], case["constraints"]);
        // Names of modules are names like others.
        let described = types::describe(&type_, &c)
            .map(|text| text.replace(":Greets", "Greets").replace(":Shown", "Shown"));
        differ(format!("{name} describe"), &case["describe"], &json!(described));
        for value in values {
            let input = &value["input"];
            for (function, result) in results(&type_, &decode(input), &c) {
                let actual =
                    result.map_or_else(|error| error, |value| json!({ "ok": encode(&value) }));
                let invalid = json!({ "error": ["is invalid"] });
                let mut expected = plain(value["results"].get(function).unwrap_or(&invalid));
                if expected.get("raise").is_some() {
                    expected = invalid;
                }
                if is_comparable(&case["type"], input, function) {
                    differ(format!("{name} {input} {function}"), &expected, &actual);
                }
            }
        }
    }
    assert_eq!(differences, 0, "{differences} of {compared} results are different");
}
