//! A backend of a usual size. What the studio says about it was compared with the code by hand.
#![allow(dead_code, unused, clippy::all)]

mod store;

use ash::prelude::*;
use ash_api::Api;
use ash_studio::Studio;
use serde_json::Value as Json;
use std::sync::LazyLock;

fn said(text: &Json) -> &str {
    text.as_str().or_else(|| text["text"].as_str()).unwrap()
}
fn lines_of(nodes: &Json, lines: &mut Vec<String>) {
    for node in nodes.as_array().unwrap() {
        let code = node["code"].as_str().unwrap_or_default();
        lines.push(format!("{}: {code}", said(&node["title"])));
        for branch in node["branches"].as_array().unwrap() {
            lines_of(&branch["nodes"], lines);
        }
    }
}
/// What the studio says about each action, and how many places it can not follow.
static ACTIONS: LazyLock<Vec<(String, Vec<String>, u64)>> = LazyLock::new(|| {
    let domains = [store::Store::domain()];
    let document = Studio::new(Api::of([]).unwrap()).domains(domains).blueprint();
    let actions = document["actions"].as_array().unwrap().iter().map(|action| {
        let mut lines = vec![];
        for stage in action["stages"].as_array().unwrap() {
            for step in stage["steps"].as_array().unwrap() {
                lines_of(&step["logic"], &mut lines);
            }
        }
        let name = action["name"].as_str().unwrap().to_owned();
        (name, lines, action["unseen"].as_u64().unwrap())
    });
    actions.collect()
});

fn lines(action: &str) -> &'static [String] {
    let (_, lines, _) = ACTIONS.iter().find(|(name, ..)| name == action).unwrap();
    lines
}
#[test]
fn only_what_nobody_can_know_has_a_mark() {
    // Handlers in a list, and a statement that is made of parts
    let expected = [
        ("p01_place_order", 1),
        ("p03_cancel_order", 1),
        ("p10_search", 3),
        ("p14_publish_event", 1),
    ];
    let found: Vec<(&str, u64)> = ACTIONS
        .iter()
        .filter(|(.., unseen)| *unseen > 0)
        .map(|(name, _, unseen)| (name.as_str(), *unseen))
        .collect();
    assert_eq!(found, expected);
}
#[test]
fn everything_that_happens_is_there() {
    let expected: [(&str, &[&str]); 6] = [
        (
            "p01_place_order",
            &[
                "Stop with an error: no items",
                "Change products",
                "Stop with an error: AppError::OutOfStock",
                "Insert into orders",
            ],
        ),
        (
            "p04_ship_batch",
            &[
                "Read from orders",
                "Refuse it: order",
                "Stop with an error: AppError::InvalidTransition",
                "Change orders",
                "Stop with an error: AppError::Timeout",
            ],
        ),
        (
            "p08_import_products",
            &[
                "Stop with an error: bad line: {line}",
                "Stop with an error: AppError::Validation(text.to_owned())",
                "Insert into products",
            ],
        ),
        (
            "p11_refund",
            &[
                "Stop with an error: cannot refund {amount}",
                "Stop with an error: AppError::PaymentDeclined",
                "Insert into ledger",
            ],
        ),
        ("p16_transfer_stock", &["Change products", "Refuse it: product", "Call commit"]),
        ("p20_drain_outbox", &["Read from outbox", "Stop repeating it", "Change outbox"]),
    ];
    for (action, parts) in expected {
        // In this order, with others in between
        let mut rest = lines(action).iter();
        for part in parts {
            let is_there = rest.any(|line| line.starts_with(part));
            assert!(is_there, "{action} should have `{part}`:\n{}", lines(action).join("\n"));
        }
    }
}
