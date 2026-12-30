//! Boolean expressions, simplified and printed like Crux does. The cases come from
//! `tools/differential/policies/formulas.exs`.

use ash_sat::Expression;
use serde_json::Value as Json;

fn expression(json: &Json) -> Expression<String> {
    let Json::Array(parts) = json else {
        return match json.as_bool() {
            Some(value) => Expression::Const(value),
            None => Expression::var(json.as_str().expect("a variable").to_owned()),
        };
    };
    match parts[0].as_str() {
        Some("and") => expression(&parts[1]).and(expression(&parts[2])),
        Some("or") => expression(&parts[1]).or(expression(&parts[2])),
        _ => expression(&parts[1]).not(),
    }
}

#[test]
fn are_simplified_and_printed_like_the_original() {
    let recorded = include_str!("formulas.jsonl").to_owned();
    // More of them, to compare without keeping them.
    let more =
        std::env::var("ASH_DIFF_FORMULAS").map(|path| std::fs::read_to_string(path).unwrap());
    let cases = recorded + &more.unwrap_or_default();
    let show = |expression: &Expression<String>| expression.render(&|name| format!("{name:?}"));
    let mut different = 0;
    for line in cases.lines() {
        let case: Json = serde_json::from_str(line).unwrap();
        let expression = expression(&case["e"]);
        let results = [show(&expression), show(&expression.simplify())];
        if results != [case["text"].as_str().unwrap(), case["simplified"].as_str().unwrap()] {
            different += 1;
            if different <= 10 {
                eprintln!("{case:#}\n{}\n{}\n", results[0], results[1]);
            }
        }
    }
    assert_eq!(different, 0, "of {} formulas are different", cases.lines().count());
}
