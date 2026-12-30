//! Chooses the cases that the repository keeps: small ones, with something new in each.

use super::{all_settings, for_each_case, is_same, items, lines, normalize, run};
use serde_json::{Value as Json, json};
use std::collections::BTreeSet;

/// What a request is about, and how it ends.
fn features(request: &Json, result: &Json, case: &Json) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let feature = case["feature"].as_str().unwrap_or("-");
    let of = |name: &str| request[name].as_str().unwrap_or("-").to_owned();
    let operation = format!("{} {} {}", of("op"), of("action"), of("on"));
    let result = normalize(result);
    let errors: Vec<&Json> = match result["errors"].as_array() {
        Some(errors) => errors.iter().collect(),
        None => vec![&result["error"]],
    };
    let mut kinds: BTreeSet<&str> = errors
        .iter()
        .flat_map(|error| items(&error["errors"]))
        .filter_map(|leaf| leaf["k"].as_str())
        .collect();
    kinds.insert(result["status"].as_str().unwrap_or("-"));
    found.insert(format!("{operation} {kinds:?}"));
    for option in request["opts"].as_object().into_iter().flatten() {
        found.insert(format!("{} {option:?} {}", of("op"), kinds.len() > 1));
    }
    for step in items(&request["q"]) {
        found.insert(format!("{operation} {}", step[0]));
    }
    let hidden = result.to_string().contains("\"ff\"");
    found.insert(format!("{operation} {hidden} {} {}", case["config"], case["tenants"]));
    for name in ["scope", "built", "as_of", "tenant", "context", "authorize"] {
        found.insert(format!("{operation} {name} {}", request[name].is_null()));
    }
    for event in items(&result["events"]) {
        found.insert(format!("{operation} {}", event[1][0]));
    }
    for log in items(&result["logs"]) {
        let title = log[1].as_str().and_then(|text| text.split('.').next());
        found.insert(format!("{operation} {} {title:?}", log[0]));
    }
    found.into_iter().map(|found| format!("{feature} {found}")).collect()
}
/// Every kind of check with where it is used.
fn checks(json: &Json, place: &str, found: &mut BTreeSet<String>) {
    match json {
        Json::Array(items) => {
            let effect = items.first().and_then(Json::as_str).filter(|_| items.len() == 2);
            let place = effect.map_or(place.to_owned(), |effect| format!("{place} {effect}"));
            items.iter().for_each(|item| checks(item, &place, found));
        }
        Json::Object(object) => {
            if let Some(kind) = object.get("c") {
                found.insert(format!("{kind} {place}"));
                return;
            }
            let place = match object.get("t").or_else(|| object.get("fields")) {
                Some(_) => format!("{} {}", json["t"], json["access"]),
                None => place.to_owned(),
            };
            object.values().for_each(|value| checks(value, &place, found));
        }
        _ => {}
    }
}

/// Compares the cases in `ASH_DIFF_CASES` with the results of the original in `ASH_DIFF_RESULTS`,
/// and prints up to `ASH_DIFF_SHOW` differences, or writes all of them to `ASH_DIFF_DIFFERENCES`.
/// `ASH_DIFF_ALL` gets both results of every request. Writes requests that are the same, and have
/// something new, to `ASH_DIFF_SELECTED`, with about `ASH_DIFF_SIZE` bytes.
#[test]
#[ignore = "a tool to compare other cases"]
fn compare() {
    let read = |name: &str| std::env::var(name).ok();
    let load = |name: &str| lines(&std::fs::read_to_string(read(name).expect(name)).unwrap());
    let number = |name: &str| read(name).map_or(0, |number| number.parse::<usize>().unwrap());
    let (cases, results) = (load("ASH_DIFF_CASES"), load("ASH_DIFF_RESULTS"));
    if read("ASH_DIFF_TRACE").is_none() {
        std::panic::set_hook(Box::new(|_| {}));
    }
    let compared = parking_lot::Mutex::new(vec![vec![]; cases.len()]);
    for settings in all_settings(&cases) {
        for_each_case(&cases, &settings, |index, case| {
            if read("ASH_DIFF_TRACE").is_some() {
                eprintln!("{} starts", case["name"]);
            }
            let own = run(case);
            if read("ASH_DIFF_TRACE").is_some() {
                eprintln!("{} ends", case["name"]);
            }
            let theirs = items(&results[index]);
            let same = theirs.iter().zip(&own).map(|(theirs, own)| is_same(theirs, own));
            compared.lock()[index] = same.zip(own.iter().cloned()).collect();
        });
    }

    let (mut same, mut different) = (0, 0);
    let mut known: BTreeSet<String> = BTreeSet::new();
    let mut selected = String::new();
    let mut differences = String::new();
    let mut all = String::new();
    for ((case, theirs), own) in cases.iter().zip(&results).zip(compared.into_inner()) {
        let (mut requests, mut expected, mut new) = (vec![], vec![], BTreeSet::new());
        for ((request, theirs), (is_same, own)) in
            items(&case["requests"]).iter().zip(items(theirs)).zip(own)
        {
            if read("ASH_DIFF_ALL").is_some() {
                let (theirs, own) = (normalize(theirs), normalize(&own));
                let name = &case["name"];
                let line = json!({
                    "case": name, "request": request, "original": theirs, "port": own, "same": is_same
                });
                all += &(line.to_string() + "\n");
            }
            if is_same {
                same += 1;
                let features = features(request, theirs, case);
                if features.iter().any(|found| !known.contains(found) && !new.contains(found)) {
                    new.extend(features);
                    requests.push(request.clone());
                    expected.push(theirs.clone());
                }
                continue;
            }
            different += 1;
            let (theirs, own) = (normalize(theirs), normalize(&own));
            let name = &case["name"];
            let line = json!({ "case": name, "request": request, "original": theirs, "port": own });
            differences += &(line.to_string() + "\n");
            if different <= number("ASH_DIFF_SHOW") {
                println!("{}: {request}\n  original: {theirs}\n  port:     {own}\n", case["name"]);
            }
        }
        checks(&json!([case["resources"], case["domain"]]), "", &mut new);
        let mut case = case.clone();
        case["requests"] = requests.into();
        case["results"] = expected.into();
        let line = case.to_string() + "\n";
        let count = new.difference(&known).count();
        // What is new gets rarer, while the file gets full.
        let limit = number("ASH_DIFF_SIZE");
        let size = selected.len() + line.len();
        if size <= limit && count > 40 * selected.len() / limit {
            known.extend(new);
            selected += &line;
        }
    }
    println!("{same} requests are the same, {different} are different");
    if let Some(path) = read("ASH_DIFF_ALL") {
        std::fs::write(path, all).unwrap();
    }
    if let Some(path) = read("ASH_DIFF_DIFFERENCES") {
        std::fs::write(path, differences).unwrap();
    }
    if let Some(path) = read("ASH_DIFF_SELECTED") {
        std::fs::write(path, selected).unwrap();
    }
}
