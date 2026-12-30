//! The messages of all errors, and of groups of them.

use super::terms::{decode, pairs};
use super::{assert_none, lines};
use ash::error::to_error_class;
use ash::{AshError, ErrorKind};
use serde_json::Value as Json;

fn error(json: &Json) -> Option<AshError> {
    let mut error = AshError::new(ErrorKind::from_name(json["error"].as_str().unwrap())?);
    let data = error.data_mut();
    data.fields = pairs(&json["fields"]);
    data.vars = pairs(&json["vars"]);
    data.path = decode(&json["path"]).as_list().unwrap().to_vec();
    data.bread_crumbs = crumbs(json);
    Some(error)
}
fn crumbs(json: &Json) -> Vec<String> {
    let crumbs = json["bread_crumbs"].as_array().unwrap().iter();
    crumbs.map(|crumb| crumb.as_str().unwrap().to_owned()).collect()
}

/// The texts of the original next to those of the port.
fn compare(case: &Json, differences: &mut Vec<String>) {
    let trim = |text: &str| text.trim().lines().map(str::trim_end).collect::<Vec<_>>().join("\n");
    let mut same = |what: &str, original: &Json, port: &str| {
        let (original, port) = (trim(original.as_str().unwrap()), trim(port));
        if original != port {
            differences
                .push(format!("{what} of {case}\n--- original\n{original}\n--- port\n{port}"));
        }
    };
    let Some(grouped) = case["errors"].as_array() else {
        match error(case) {
            Some(error) => same("message", &case["message"], &error.to_string()),
            None => same("name", &case["error"], "unknown"),
        }
        return;
    };
    let Some(errors) = grouped.iter().map(error).collect::<Option<Vec<_>>>() else { return };
    let class = to_error_class(errors);
    let class = crumbs(case).into_iter().rev().fold(class, AshError::bread_crumb);
    same("class", &case["class"], class.name());
    same("message", &case["message"], &class.to_string());
    same("descriptions", &case["descriptions"], &class.descriptions());
}

#[test]
fn messages() {
    crate::configure();
    let mut differences = vec![];
    lines("errors.jsonl").iter().for_each(|case| compare(case, &mut differences));
    assert_none(&differences);
}
