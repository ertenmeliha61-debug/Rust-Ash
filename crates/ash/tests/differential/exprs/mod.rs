//! Expressions and filters: resolving names, evaluation, statements, simplification, and
//! reasoning. The inputs are made by `tools/differential/exprs`.

mod codec;
mod normalize;
mod resources;
mod sample;
pub mod special;

use ash::expr::function::{Evaluated, builtin};
use ash::expr::{BoolOp, EvalOpts, Operator, TemplateOpts, eval, fill_template};
use ash::filter::{self, FilterInput, HydrateContext, hydrate_refs, optimized};
use ash::prelude::*;
use ash::sort::{SortField, SortInput};
use ash::types::resolver::{self, Callable, TypeInfo};
use ash_sat::{Expression, Formula, ScenarioOptions};
use codec::{encode, encode_all, encode_expr, encode_ref, errors, expr, exprs, value};
use normalize::Outcome;
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[test]
fn expressions() {
    replay(&folder().join("cases.jsonl"));
}
/// What applications can add to expressions: types, functions, and custom expressions. They are
/// settings, which would change the manifests of other tests, so this has a process of its own.
#[test]
fn special_expressions() {
    let test = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["exprs::other_cases", "--exact", "--ignored", "--nocapture"])
        .env("DIFFERENTIAL_EXPRS", folder().join("special.jsonl"))
        .status();
    assert!(test.unwrap().success());
}
/// The cases in the file that the variable `DIFFERENTIAL_EXPRS` names.
#[test]
#[ignore = "needs a file made by `tools/differential/exprs`"]
fn other_cases() {
    super::configure();
    ash::config::update(special::configure);
    replay(Path::new(&std::env::var("DIFFERENTIAL_EXPRS").unwrap()));
}
fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/differential/exprs")
}
fn replay(file: &Path) {
    super::configure();
    let mut records: Vec<Record> = vec![];
    let mut compared = 0;
    let mut expected: BTreeMap<&str, usize> = BTreeMap::new();
    let mut differences = vec![];
    let text = std::fs::read_to_string(file).unwrap();
    for case in text.lines().map(|line| serde_json::from_str::<Json>(line).unwrap()) {
        if case["op"] == "records" {
            records = case["records"].as_array().unwrap().iter().map(codec::record).collect();
            continue;
        }
        compared += 1;
        let run = |case: &Json| {
            let run = std::panic::AssertUnwindSafe(|| run(case, &records));
            std::panic::catch_unwind(run).unwrap_or_else(|_| json!("panicked"))
        };
        match normalize::compare(&case, &run) {
            Outcome::Same => {}
            Outcome::Expected(reason) => *expected.entry(reason).or_default() += 1,
            Outcome::Different(difference) => differences.push(difference),
        }
    }
    println!("{compared} compared, {} different", differences.len());
    expected.iter().for_each(|(reason, count)| println!("{count} differ as expected: {reason}"));
    if !differences.is_empty() {
        let limit = std::env::var("DIFFERENTIAL_SHOW").ok().and_then(|n| n.parse().ok());
        let shown: Vec<_> = differences.iter().take(limit.unwrap_or(20)).cloned().collect();
        panic!(
            "{} results differ from the original:

{}",
            differences.len(),
            shown.join(
                "

"
            )
        );
    }
}

fn run(case: &Json, records: &[Record]) -> Json {
    let result = match case["op"].as_str().unwrap() {
        "hydrate" => hydrate(case),
        "eval" => evaluate(case, records),
        "apply" => apply(case),
        "types" => types(case),
        "fill" => fill(case, records),
        "parse" => parse(case),
        "inspect" => inspect(case),
        "get_filter" => get_filter(case),
        "subset" => subset(case),
        "combine" => combine(case),
        "sort" => sort(case),
        // Every thread has its own tables.
        "read" => std::thread::scope(|scope| scope.spawn(|| read(case)).join().unwrap()),
        "solve" => Ok(solve(case)),
        "scenarios" => Ok(scenarios(case)),
        op => panic!("unknown operation {op}"),
    };
    result.unwrap_or_else(|error| errors(&error))
}

fn resource(case: &Json) -> Resource {
    codec::resource(case["resource"].as_str().unwrap_or("Thing"))
}
fn context(case: &Json) -> HydrateContext {
    HydrateContext { public: case["public"] == true, ..HydrateContext::new(resource(case)) }
}
fn typed(type_: Option<TypeInfo>) -> Json {
    let Some((type_, constraints)) = type_ else { return Json::Null };
    let mut names: Vec<String> = constraints.iter().map(|(name, _)| format!("{name:?}")).collect();
    names.sort();
    json!([codec::type_name(&type_), names])
}

fn hydrate(case: &Json) -> Result<Json> {
    let expr = hydrate_refs(&expr(&case["expr"]), &context(case))?;
    Ok(json!({
        "expr": encode_expr(&expr),
        "text": format!("{expr:?}"),
        "type": typed(resolver::determine_type(&expr)),
    }))
}
fn evaluated(result: Result<Evaluated>) -> Result<Json> {
    Ok(match result? {
        Evaluated::Known(value) => json!({"value": encode(&value)}),
        Evaluated::Unknown => json!("unknown"),
    })
}
fn evaluate(case: &Json, records: &[Record]) -> Result<Json> {
    let record = |field: &str| Some(records[case[field].as_u64()? as usize].clone());
    evaluated(eval(
        &expr(&case["expr"]),
        &EvalOpts {
            resource: Some(resource(case)),
            record: record("record"),
            parent: record("parent").into_iter().collect(),
            unknown_on_unknown_refs: case["unknown"] == true,
            ..Default::default()
        },
    ))
}
fn apply(case: &Json) -> Result<Json> {
    let args = exprs(&case["args"]);
    let call = match (case["operator"].as_str(), &args[..]) {
        (Some(operator), [left, right]) => Expr::op(operator, left, right),
        _ => Expr::call(case["function"].as_str().unwrap(), args),
    };
    evaluated(eval(&call, &EvalOpts::default()))
}
fn types(case: &Json) -> Result<Json> {
    let callable = match case["operator"].as_str() {
        Some(operator) => Callable::Operator(Operator::from_symbol(operator).unwrap()),
        None => Callable::Function(builtin(case["function"].as_str().unwrap()).unwrap()),
    };
    let args: Vec<Expr> = exprs(&case["args"])
        .iter()
        .map(|arg| hydrate_refs(arg, &context(case)))
        .collect::<Result<_>>()?;
    let known = case.get("known").map(|name| (codec::type_named(name), Keyword::new()));
    let (types, returns) = resolver::determine_types(callable, &args, known.as_ref());
    Ok(json!({"types": types.into_iter().map(typed).collect::<Json>(), "returns": typed(returns)}))
}
fn fill(case: &Json, records: &[Record]) -> Result<Json> {
    let actor = match case["actor"].as_u64() {
        Some(index) => records[index as usize].clone().into(),
        None => value(&case["actor"]),
    };
    let map = |field: &str| value(&case[field]).as_map().unwrap().clone();
    let filled = fill_template(
        &expr(&case["expr"]),
        &TemplateOpts {
            actor: Some(&actor),
            args: Some(&map("args")),
            context: Some(&map("context")),
            tenant: Some(&value(&case["tenant"])),
            ..Default::default()
        },
    )?;
    Ok(json!({"expr": encode_expr(&filled), "text": format!("{filled:?}")}))
}

fn parse_filter(case: &Json, field: &str) -> Result<Filter> {
    let statement: FilterInput = match expr(&case[field]) {
        Expr::Value(value) => value.into(),
        expr => expr.into(),
    };
    match case["public"] == true {
        true => Filter::parse_input(resource(case), statement),
        false => Filter::parse(resource(case), statement),
    }
}
fn parse(case: &Json) -> Result<Json> {
    let filter = parse_filter(case, "filter")?;
    let Some(expression) = &filter.expression else { return Ok(Json::Null) };
    Ok(json!({"expr": encode_expr(expression), "text": format!("{filter:?}")}))
}
fn inspect(case: &Json) -> Result<Json> {
    let expression = parse_filter(case, "filter")?.expression.unwrap_or_else(|| true.into());
    let filter = Filter { resource: resource(case), expression: Some(expression.clone()) };
    let refs = filter::list_refs(&expression, false, false);
    let refs = refs.iter().map(|r| json!([encode_ref(r), r.simple_equality == Some(true)]));
    let paths = |exists| -> Json {
        let paths = filter::relationship_paths(&expression, exists);
        paths.iter().map(|path| path.iter().map(Atom::as_str).collect::<Json>()).collect()
    };
    let equal = |name: &Json| {
        let name = name.as_str().unwrap();
        let value = filter::fetch_simple_equality_predicate(&expression, name.into());
        (name.to_owned(), value.iter().map(encode).collect::<Json>())
    };
    // A filter that matches nothing has no predicates in the original.
    let predicates = |predicates: &[Expr]| match predicates {
        [expr] if expr.is_false() => json!(false),
        predicates => encode_all(predicates),
    };
    let simple = match filter.to_simple_filter() {
        Ok(simple) => predicates(&simple.predicates),
        Err(error) => errors(&error),
    };
    Ok(json!({
        "refs": refs.collect::<Json>(),
        "expanded": filter::list_refs(&expression, true, false).iter().map(encode_ref).collect::<Json>(),
        "paths": paths(false),
        "exists_paths": paths(true),
        "predicates": encode_all(&filter::list_predicates(&expression)),
        "simple": simple,
        "lossy": predicates(&filter.to_simple_filter_lossy().predicates),
        "equal": Json::Object(case["fields"].as_array().unwrap().iter().map(equal).collect()),
        "parent": filter::has_parent_expr(&expression),
    }))
}
fn get_filter(case: &Json) -> Result<Json> {
    let filter = filter::get_filter(resource(case), &value(&case["id"]))?;
    Ok(json!({"filter": encode(&filter.into())}))
}

fn subset(case: &Json) -> Result<Json> {
    let certain = |result: Option<bool>| result.map_or(json!({"a": "maybe"}), Json::from);
    let (left, right) = (parse_filter(case, "left")?, parse_filter(case, "right")?);
    let query = Query::new(resource(case)).filter(expr(&case["left"]));
    let right_expr = || expr(&case["right"]);
    Ok(json!({
        "strict": certain(left.strict_subset(&right)),
        "certain": left.strict_subset_of(&right),
        "subset": certain(query.subset_of(right_expr())?),
        "superset": certain(query.superset_of(right_expr())?),
        "equivalent": certain(query.equivalent_to(right_expr())?),
    }))
}
fn combine(case: &Json) -> Result<Json> {
    let side = |field: &str| hydrate_refs(&expr(&case[field]), &context(case));
    let (left, right) = (side("left")?, side("right")?);
    Ok(json!({
        "and": encode_expr(&optimized(BoolOp::And, left.clone(), right.clone())),
        "or": encode_expr(&optimized(BoolOp::Or, left, right)),
    }))
}

fn sort(case: &Json) -> Result<Json> {
    let input = value(&case["sort"]);
    // Items are read one after the other, so that the first invalid one is reported.
    let item = |item: &Value| SortInput::from_value(&Value::list([item.clone()]));
    let sort = if case["public"] == true {
        match &input {
            Value::Str(text) => ash::sort::parse_input(resource(case), &**text)?,
            Value::List(items) => {
                let resolve =
                    |value: &Value| ash::sort::parse_input_with(resource(case), item(value)?, None);
                let sorts: Vec<SortInput> = items.iter().map(resolve).collect::<Result<_>>()?;
                SortInput(sorts.into_iter().flat_map(|sort| sort.0).collect())
            }
            input => {
                ash::sort::parse_input_with(resource(case), SortInput::from_value(input)?, None)?
            }
        }
    } else {
        let mut query = Query::new(resource(case));
        let items = match &input {
            Value::List(items) => items.iter().map(item).collect(),
            input => vec![SortInput::from_value(input)],
        };
        for item in items {
            query = query.sort(item?);
            if let Some(error) = query.to_error() {
                return Err(error);
            }
        }
        (&query.sort).into()
    };
    Ok(sort.0.iter().map(|item| json!([sort_field(&item.field), item.order.as_str()])).collect())
}
fn sort_field(field: &SortField) -> Json {
    match field {
        SortField::Name { name, .. } => json!({"field": name.as_str()}),
        SortField::Aggregate(aggregate) => json!({"field": aggregate.name.to_string()}),
        SortField::Calculation(calculation) => {
            let module = &calculation.module;
            let expr = module
                .has_expression()
                .then(|| encode_expr(&module.expression(&calculation.context)));
            let name = calculation.calc_name.map_or(calculation.name.clone(), Value::from);
            json!({
                "calculation": name.to_string(),
                "args": encode(&calculation.context.arguments.clone().into()),
                "expr": expr,
            })
        }
        other => json!(format!("{other:?}")),
    }
}

/// Records that are read, sorted by an expression, with one that is calculated.
fn read(case: &Json) -> Result<Json> {
    for fields in case["records"].as_array().unwrap() {
        ash::seed::seed_record(codec::record(&json!(["Special", fields])), ())?;
    }
    let load: Vec<&str> =
        case["load"].as_array().unwrap().iter().map(|name| name.as_str().unwrap()).collect();
    let mut query = Query::new(codec::resource("Special")).filter(expr(&case["filter"]));
    for sort in case["sort"].as_array().unwrap() {
        let sort = codec::value(&json!({"kw": [[sort[0], {"a": sort[1]}]]}));
        query = query.sort(SortInput::from_value(&sort)?);
    }
    let query = query.sort("id").load(&load[..]).calculate_with(
        "made",
        codec::type_named(&case["type"][0]),
        expr(&case["calculate"]),
        (),
        ash::query::CalculateOpts {
            constraints: value(&case["type"][1]).to_keyword().unwrap_or_default(),
            ..Default::default()
        },
    );
    let records = ash::read(query, ())?;
    let row = |record: &Record| {
        let loaded: Json = load.iter().map(|name| encode(&record[*name])).collect();
        json!([encode(&record["id"]), encode(&record.calculations["made"]), loaded])
    };
    Ok(records.iter().map(row).collect())
}

fn formula(json: &Json) -> Expression<i64> {
    match json {
        Json::Bool(value) => Expression::Const(*value),
        Json::Array(parts) => match (parts[0].as_str().unwrap(), &parts[1..]) {
            ("not", [inner]) => formula(inner).not(),
            ("and", [left, right]) => formula(left).and(formula(right)),
            (_, parts) => formula(&parts[0]).or(formula(&parts[1])),
        },
        variable => Expression::Variable(variable.as_i64().unwrap()),
    }
}
fn encode_formula(formula: &Expression<i64>) -> Json {
    match formula {
        Expression::Const(value) => json!(value),
        Expression::Variable(variable) => json!(variable),
        Expression::Not(inner) => json!(["not", encode_formula(inner)]),
        Expression::And(left, right) => json!(["and", encode_formula(left), encode_formula(right)]),
        Expression::Or(left, right) => json!(["or", encode_formula(left), encode_formula(right)]),
    }
}
fn solve(case: &Json) -> Json {
    let formula = formula(&case["formula"]);
    json!({
        "satisfiable": Formula::from_expression(&formula).is_satisfiable(),
        "simplified": encode_formula(&formula.simplify()),
    })
}
fn scenarios(case: &Json) -> Json {
    let formula = Formula::from_expression(&formula(&case["formula"]));
    let scenarios = formula.satisfying_scenarios(&ScenarioOptions::default());
    let scenario = |mut scenario: Vec<(i64, bool)>| {
        scenario.sort();
        scenario.into_iter().map(|(variable, value)| json!([variable, value])).collect::<Json>()
    };
    json!({"scenarios": scenarios.into_iter().map(scenario).collect::<Json>()})
}
