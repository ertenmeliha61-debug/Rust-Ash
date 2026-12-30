//! Types: casting, constraints, storage and comparison of values.

mod actions;
mod codec;
mod compare;
mod definitions;
mod special;
mod values;

use ash::types;
use ash::{Keyword, TypeRef, Value, kw};
use codec::decode;
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use values::type_of;

struct Report {
    /// How many constraints, values, pairs and expressions were given.
    inputs: usize,
    /// How many results were compared.
    results: usize,
    /// By what is different: how many, and the first ones.
    differences: BTreeMap<String, (usize, Vec<String>)>,
}
impl Report {
    fn add(&mut self, kind: String, input: impl FnOnce() -> String) {
        let entry = self.differences.entry(kind).or_default();
        entry.0 += 1;
        if entry.1.len() < limit() {
            entry.1.push(input());
        }
    }
}
fn limit() -> usize {
    std::env::var("ASH_DIFFERENTIAL_EXAMPLES").ok().and_then(|n| n.parse().ok()).unwrap_or(3)
}

fn read(path: &Path) -> Vec<Json> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
}
/// Compares with the results in a file, and prints what is different.
fn replay(inputs: &Path, results: &Path, compare: impl Fn(&Json, usize, &Json, &mut Report)) {
    crate::configure();
    definitions::define();
    let mut inputs = read(inputs);
    let atoms = inputs.remove(0);
    for name in atoms["atoms"].as_array().unwrap() {
        ash::Atom::new(name.as_str().unwrap());
    }
    let results = read(results);
    assert_eq!(inputs.len(), results.len());
    let mut report = Report { inputs: 0, results: 0, differences: BTreeMap::new() };
    for (index, (input, expected)) in inputs.iter().zip(&results).enumerate() {
        compare(input, index, expected, &mut report);
    }
    let total: usize = report.differences.values().map(|(count, _)| count).sum();
    for (kind, (count, examples)) in &report.differences {
        println!("== {kind}: {count}");
        examples.iter().for_each(|example| println!("{example}"));
    }
    println!("compared {} results of {} inputs", report.results, report.inputs);
    assert_eq!(total, 0, "{total} differences");
}

/// The inputs and results in the repository.
#[test]
fn recorded_values() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/differential/types");
    replay(&dir.join("inputs.jsonl"), &dir.join("results.jsonl"), compare::values);
}

#[test]
fn recorded_actions() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/differential/types");
    replay(&dir.join("action_inputs.jsonl"), &dir.join("action_results.jsonl"), compare::actions);
}

/// The files that `ASH_DIFFERENTIAL_INPUTS` and `ASH_DIFFERENTIAL_RESULTS` name.
fn other_files() -> [PathBuf; 2] {
    ["ASH_DIFFERENTIAL_INPUTS", "ASH_DIFFERENTIAL_RESULTS"].map(|name| {
        std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set, see the README")).into()
    })
}
#[test]
#[ignore = "compares files that are not in the repository"]
fn other_values() {
    let [inputs, results] = other_files();
    replay(&inputs, &results, compare::values);
}
#[test]
#[ignore = "compares files that are not in the repository"]
fn other_actions() {
    let [inputs, results] = other_files();
    replay(&inputs, &results, compare::actions);
}

/// Reads what Elixir has encrypted, calculates the same hashes, and writes encrypted values to the
/// file named by `ASH_DIFFERENTIAL_ENCRYPTED`, for `crypto.exs` to read.
#[test]
fn encrypted_values() {
    crate::configure();
    definitions::define();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/differential/types");
    let mut lines = String::new();
    for mut case in read(&dir.join("crypto.jsonl")) {
        let inner = kw! {
            inner_type: type_of(&case["type"]),
            inner_constraints: decode(&case["constraints"]).to_keyword().unwrap(),
        };
        let value = decode(&case["value"]);
        let init = |type_: &str, name: &str, key: &str| {
            let keys = decode(&json!({ "fun": key }));
            let constraints = Keyword::from([(name, keys)]).merge(&inner);
            types::init(&type_.into(), constraints).unwrap()
        };
        let encrypted = case["encrypted"].as_object_mut().unwrap();
        for (keys, stored) in encrypted {
            let type_ = TypeRef::from("encrypted");
            let constraints = init("encrypted", "keys", keys);
            let native = Value::binary(codec::unhex(stored[0].as_str().unwrap()));
            let read = types::cast_stored(&type_, native, &constraints);
            // `94e5` is read as `9400000`.
            let same = read.as_ref().is_ok_and(|read| types::equal(&type_, read, &value, &inner));
            assert!(same, "{keys} {inner:?} {value:?} {read:?}");
            let embedded = decode(&stored[1]);
            assert_eq!(types::cast_from_embedded(&type_, embedded, &constraints), read);

            let native = types::dump_to_native(&type_, value.clone(), &constraints).unwrap();
            assert_eq!(types::cast_stored(&type_, native.clone(), &constraints), read);
            let embedded = types::dump_to_embedded(&type_, value.clone(), &constraints).unwrap();
            let Value::Binary(native) = native else { panic!("{native:?} is not binary") };
            *stored = json!([codec::hex(&native), embedded.to_json()]);
        }
        // Elixir does not define the order of the keys of maps, which their hashes depend on.
        if !["map", "Money"].contains(&case["type"].as_str().unwrap_or_default()) {
            for (key, hash) in case["hashes"].as_object().unwrap() {
                let constraints = init("hmac", "key", key);
                let native = types::dump_to_native(&"hmac".into(), value.clone(), &constraints);
                let expected = Value::binary(codec::unhex(hash.as_str().unwrap()));
                assert_eq!(native, Ok(expected), "{key} {value:?}");
            }
        }
        lines.push_str(&format!("{case}\n"));
    }
    if let Ok(path) = std::env::var("ASH_DIFFERENTIAL_ENCRYPTED") {
        std::fs::write(path, lines).unwrap();
    }
}

/// Values that upstream generates are valid here. Writes values that are generated here to the file
/// named by `ASH_DIFFERENTIAL_GENERATED`, for `generated.exs` to check.
#[test]
fn generated_values() {
    crate::configure();
    definitions::define();
    let file = std::env::var("ASH_DIFFERENTIAL_INPUTS").map(PathBuf::from).unwrap_or_else(|_| {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/differential/types/generated.jsonl")
    });
    let mut lines = String::new();
    let mut invalid = vec![];
    for mut group in read(&file) {
        let type_ = type_of(&group["type"]);
        let constraints = match &group["constraints"] {
            Json::Array(_) => Keyword::new(),
            constraints => codec::decode_keyword(&constraints["kw"]),
        };
        // Constraints of lists in lists are only checked here.
        let Ok(constraints) = types::init(&type_, constraints) else { continue };
        let cast = |value: Value| {
            let value = types::cast_input(&type_, value, &constraints)?;
            types::apply_constraints(&type_, value, &constraints)
        };
        // Casting what was cast does not change it.
        let problem = |value: Value| {
            let value = match cast(value) {
                Ok(value) => value,
                Err(error) => return Some(format!("{error:?}")),
            };
            match cast(value.clone()) {
                Ok(again) if types::equal(&type_, &value, &again, &constraints) => None,
                again => Some(format!("changes to {again:?}")),
            }
        };
        for value in group["values"].as_array().unwrap() {
            if let Some(problem) = problem(decode(value)) {
                let (type_, constraints) = (&group["type"], &group["constraints"]);
                invalid.push(format!("{type_} {constraints}\n  {value}\n  {problem}"));
            }
        }
        match types::generator(&type_, &constraints) {
            Some(generator) => {
                // There may be no value that satisfies the constraints.
                let values = values::safe(|| generator.sample_many(10)).unwrap_or_default();
                let (valid, others): (Vec<_>, Vec<_>) = values
                    .iter()
                    .map(|value| (codec::encode(value), problem(value.clone())))
                    .partition(|(_, problem)| problem.is_none());
                for (value, problem) in others {
                    println!("generated {} {value} {}", group["type"], problem.unwrap());
                }
                group["values"] = valid.into_iter().map(|(value, _)| value).collect();
                lines.push_str(&format!("{group}\n"));
            }
            None => {
                let (type_, constraints) = (&group["type"], &group["constraints"]);
                invalid.push(format!("{type_} {constraints} can not be generated"));
            }
        }
    }
    if let Ok(path) = std::env::var("ASH_DIFFERENTIAL_GENERATED") {
        std::fs::write(path, lines).unwrap();
    }
    assert!(invalid.is_empty(), "{} are not valid:\n{}", invalid.len(), invalid.join("\n"));
}
