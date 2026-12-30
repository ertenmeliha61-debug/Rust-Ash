//! Checks what the port says about how two filters relate on records.

use super::codec;
use super::resources::Thing;
use ash::expr::{BoolOp, EvalOpts, eval_hydrated, function::Evaluated};
use ash::filter::{HydrateContext, hydrate_refs};
use ash::prelude::*;
use serde_json::Value as Json;
use std::collections::BTreeMap;

/// What the records show about the filters `left` and `right`.
#[derive(Debug, Default)]
pub struct Facts {
    both: bool,
    only_left: bool,
    only_right: bool,
}
impl Facts {
    /// Looks at the filters themselves, or at the expressions before they are simplified.
    pub fn collect(case: &Json, simplified: bool) -> Option<Facts> {
        let mut values: BTreeMap<String, Vec<Json>> = BTreeMap::new();
        collect_values(&case["left"], &mut values);
        collect_values(&case["right"], &mut values);
        let parse = |field: &str| {
            let expr = codec::expr(&case[field]);
            match simplified {
                true => Filter::parse(Thing.into(), expr).ok()?.expression,
                false => hydrate_refs(&expr, &HydrateContext::new(Thing.into())).ok(),
            }
        };
        let (left, right) = (parse("left")?, parse("right")?);
        let mut facts = Facts::default();
        // A linear congruential generator is random enough, and always gives the same records.
        let mut random = 1u64;
        for _ in 0..5000 {
            let mut record = Record::new(Thing);
            for (name, values) in &values {
                random = random.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                record.put(
                    name.as_str(),
                    codec::value(&values[(random >> 33) as usize % values.len()]),
                );
            }
            record.put("parent", Record::new(Thing).with("id", record.value("parent_id")));
            record.put("children", Value::list(Vec::<Value>::new()));
            let opts = EvalOpts { record: Some(record), ..Default::default() };
            match (truth(&left, &opts) == Some(true), truth(&right, &opts) == Some(true)) {
                (true, true) => facts.both = true,
                (true, false) => facts.only_left = true,
                (false, true) => facts.only_right = true,
                (false, false) => {}
            }
        }
        Some(facts)
    }
    /// Whether one of the filters matches nothing, so that every answer is right.
    pub fn are_empty(&self, relation: &str) -> bool {
        !self.both && if relation == "subset" { !self.only_left } else { !self.only_right }
    }
    /// Whether nothing contradicts an answer: `true` when one filter includes the other, `false` when
    /// no record matches both, and `maybe`.
    pub fn allow(&self, relation: &str, answer: &Json) -> bool {
        match (relation, answer.as_bool()) {
            (_, None) => true,
            (_, Some(false)) => !self.both,
            ("subset", Some(true)) => !self.only_left,
            ("equivalent", Some(true)) => !self.only_left && !self.only_right,
            (_, Some(true)) => !self.only_right,
        }
    }
}

/// The value of a filter in the logic of databases, where `false and nil` is `false` in any order.
fn truth(filter: &Expr, opts: &EvalOpts) -> Option<bool> {
    match filter {
        Expr::Bool(op, left, right) => {
            // The value that decides the result on its own
            let decisive = *op == BoolOp::Or;
            match (truth(left, opts), truth(right, opts)) {
                (left, right) if [left, right].contains(&Some(decisive)) => Some(decisive),
                (Some(_), Some(_)) => Some(!decisive),
                _ => None,
            }
        }
        Expr::Not(inner) => truth(inner, opts).map(|value| !value),
        expr => match eval_hydrated(expr, opts) {
            Ok(Evaluated::Known(value)) if !value.is_nil() => Some(value.is_truthy()),
            _ => None,
        },
    }
}

/// The values that fields are compared with, and the ones next to them.
fn collect_values(json: &Json, values: &mut BTreeMap<String, Vec<Json>>) {
    let field = |json: &Json| {
        let reference = json.get("ref")?.as_array()?;
        let path = reference[0].as_array()?;
        let name = reference[1].as_str()?;
        match path.is_empty() {
            true => Some(name.to_owned()),
            false => (name == "id").then(|| "parent_id".to_owned()),
        }
    };
    if let Some(name) = field(json) {
        let defaults = match name.as_str() {
            "tags" => serde_json::json!([null, [], ["a"], ["b"], ["a", "b"], ["b", "c"]]),
            "int" | "int2" => serde_json::json!([null, 0, 1, 2, 3, 4]),
            "bool" => serde_json::json!([null, true, false]),
            "str" => serde_json::json!([null, "", "a", "b", "ab", "zz"]),
            "ci" => serde_json::json!([null, {"ci": ""}, {"ci": "A"}, {"ci": "zz"}]),
            "status" => serde_json::json!([null, {"a": "draft"}, {"a": "live"}, {"a": "zz"}]),
            "id" | "parent_id" => {
                serde_json::json!([null, "00000000-0000-4000-8000-000000000000"])
            }
            "flt" => serde_json::json!([null, {"f": "-9.0"}, {"f": "0.7"}, {"f": "1.0e20"}]),
            "dec" => serde_json::json!([null, {"d": "-9"}, {"d": "0.7"}, {"d": "1E+9"}]),
            "date" => serde_json::json!([null, {"date": "1900-01-01"}, {"date": "2100-01-01"}]),
            _ => serde_json::json!([null]),
        };
        let values = values.entry(name).or_insert_with(|| defaults.as_array().unwrap().clone());
        values.dedup();
    }
    if let Some([_, left, right]) = json.get("op").and_then(Json::as_array).map(Vec::as_slice) {
        for (reference, literal) in [(left, right), (right, left)] {
            if let Some(name) = field(reference) {
                collect_values(reference, values);
                let literals = literal.as_array().cloned().unwrap_or_else(|| vec![literal.clone()]);
                let is_literal = |json: &Json| field(json).is_none();
                values.get_mut(&name).unwrap().extend(literals.into_iter().filter(is_literal));
            }
        }
    }
    match json {
        Json::Object(object) => object.values().for_each(|value| collect_values(value, values)),
        Json::Array(items) => items.iter().for_each(|value| collect_values(value, values)),
        _ => {}
    }
}
