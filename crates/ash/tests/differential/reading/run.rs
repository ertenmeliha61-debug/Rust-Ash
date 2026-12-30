//! Runs requests, like `Q.Runner` in `tools/differential/reading/run.exs`.

use super::Layer;
use super::codec::*;
use ash::AsOf;
use ash::filter::FilterInput;
use ash::load::LoadItem;
use ash::opts::StreamStrategy;
use ash::page::{PageOpts, PageRequest, Results};
use ash::prelude::*;
use ash::query::{AggregateOpts, Combination, CombinationType, QueryCalculation, QueryPart};
use ash::resource::{AggregateKind, CustomAggregate};
use ash::sort::{SortField, SortInput, SortInputItem, SortOrder, UntrustedSort};
use serde_json::{Value as Json, json};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

pub fn run(request: &Json) -> Json {
    let layer = if request["layer"] == "mnesia" { Layer::MNESIA } else { Layer::ETS };
    match catch_unwind(AssertUnwindSafe(|| go(request, layer))) {
        Ok(Ok(result)) => result,
        Ok(Err(error)) => failed(error),
        Err(panic) => {
            let text = panic.downcast_ref::<String>().cloned();
            let text = text.or_else(|| panic.downcast_ref::<&str>().map(|text| text.to_string()));
            json!({ "panic": text })
        }
    }
}
pub fn failed(error: AshError) -> Json {
    json!({ "error": encode_error(&ash::error::to_error_class(error)) })
}

pub fn go(r: &Json, l: Layer) -> Result<Json> {
    let q = || query(&r["q"], l);
    let opts = options(r, l);
    let field = || text(&r["field"]);
    let ok = |result: Json| Ok(json!({ "ok": result }));
    let one = |record: Option<Record>| ok(record.as_ref().map_or(Json::Null, encode_record));
    match text(&r["op"]) {
        "read" => {
            let results = ash::read(q(), opts)?;
            if r["pages"].is_null() {
                return ok(encode_results(&results));
            }
            Ok(json!({ "pages": follow(results, items(&r["pages"])) }))
        }
        "read_one" => one(ash::read_one(q(), opts)?),
        "read_first" => one(ash::read_first(q(), opts)?),
        "count" => ok(json!(ash::count(q(), opts)?)),
        "exists" => ok(json!(ash::exists(q(), opts)?)),
        "first" => ok(encode(&ash::first(q(), field(), opts)?)),
        "sum" => ok(encode(&ash::sum(q(), field(), opts)?)),
        "list" => ok(encode(&Value::list(ash::list(q(), field(), opts)?))),
        "max" => ok(encode(&ash::max(q(), field(), opts)?)),
        "min" => ok(encode(&ash::min(q(), field(), opts)?)),
        "avg" => ok(encode(&ash::avg(q(), field(), opts)?)),
        "stream" => {
            let records = ash::stream(q(), opts)?.collect::<Result<Vec<_>>>()?;
            ok(encode_records(&records))
        }
        "get" => {
            let (resource, id) = (l.resource(text(&r["r"])), decode(&r["id"], l));
            if opts.not_found_error == Some(false) {
                one(ash::get_optional(resource, id, opts)?)
            } else {
                one(Some(ash::get(resource, id, opts)?))
            }
        }
        // The query that ran, and what reading it again returns
        "read_query" => {
            let (first, query) = ash::read_returning_query(q(), opts.clone())?;
            let ran = query_ran(&query);
            let again = Opts { page: None, load: None, action: None, ..opts };
            let again = match ash::read(query, again) {
                Ok(results) => json!({ "ok": encode_results(&results) }),
                Err(error) => failed(error),
            };
            Ok(json!({ "ok": encode_results(&first), "query": ran, "again": again }))
        }
        "reload" => {
            let resource = l.resource(text(&r["r"]));
            let read_opts = options(&json!({ "opts": r["read_opts"] }), l);
            let mut record = ash::get(resource, decode(&r["id"], l), read_opts)?;
            if r["missing"] == true {
                record.put(resource.primary_key()[0], 999);
            }
            if opts.not_found_error == Some(false) {
                one(ash::reload_optional(&record, opts)?)
            } else {
                one(Some(ash::reload(&record, opts)?))
            }
        }
        "aggregate" => {
            let aggregates = items(&r["aggregates"]).iter().map(|aggregate| {
                let kind = AggregateKind::parse(text(&aggregate[1])).unwrap();
                (Atom::new(text(&aggregate[0])), kind, aggregate_opts(&aggregate[2], l))
            });
            ok(encode(&Value::map(ash::aggregate(q(), aggregates.collect(), opts)?)))
        }
        "load" => {
            let read_opts = r.get("read_opts").map(|o| options(&json!({ "opts": o }), l));
            let data = ash::read(q(), read_opts.unwrap_or_default())?;
            if r["one"] == true {
                let first = data.into_iter().next();
                return one(match r.get("load_query") {
                    Some(other) => ash::load_query(first, query(other, l), opts)?,
                    None => ash::load(first, load(&r["load"], l), opts)?,
                });
            }
            ok(encode_results(&match r.get("load_query") {
                Some(other) => ash::load_query(data, query(other, l), opts)?,
                None => ash::load(data, load(&r["load"], l), opts)?,
            }))
        }
        "calculate" => {
            let (resource, name) = (l.resource(text(&r["r"])), text(&r["calculation"]));
            ok(encode(&match &r["id"] {
                Json::Null => ash::calculate(resource, name, opts)?,
                id => {
                    let loaded = r.get("loaded").map(|loaded| load(loaded, l));
                    let loaded = opts! { load: loaded.unwrap_or_default() };
                    ash::calculate(ash::get(resource, decode(id, l), loaded)?, name, opts)?
                }
            }))
        }
        op => panic!("unknown request: {op}"),
    }
}

fn query_ran(query: &Query) -> Json {
    let names = |names: Vec<Atom>| {
        let mut names: Vec<String> = names.iter().map(Atom::to_string).collect();
        names.sort();
        names.dedup();
        names
    };
    let filter = query.filter.as_ref().and_then(|filter| filter.expression.as_ref());
    json!({
        "limit": query.limit,
        "offset": query.offset,
        "select": query.select.clone().map(names),
        "load": names(query.load.keys().copied().collect()),
        "sort": query.sort.len(),
        "filtered": filter.is_some(),
        "action": query.action.as_ref().map(|action| action.name.to_string()),
        "valid": query.to_error().is_none(),
    })
}

/// Goes from page to page.
fn follow(results: Results, requests: &[Json]) -> Json {
    let mut out = vec![json!({ "ok": encode_results(&results) })];
    let Some(mut page) = results.into_page() else {
        out.push(json!({ "error": { "exception": "not a page" } }));
        return Json::Array(out);
    };
    for request in requests {
        let request = match request {
            Json::Number(number) => PageRequest::Number(number.as_u64().unwrap() as usize),
            name => match text(name) {
                "next" => PageRequest::Next,
                "prev" => PageRequest::Prev,
                "first" => PageRequest::First,
                "last" => PageRequest::Last,
                _ => PageRequest::Current,
            },
        };
        match ash::page(&page, request) {
            Ok(next) => {
                out.push(json!({ "ok": encode_page(&next) }));
                page = next;
            }
            Err(error) => {
                out.push(failed(error));
                break;
            }
        }
    }
    Json::Array(out)
}

// Queries

pub fn query(q: &Json, l: Layer) -> Query {
    let mut query = Query::new(l.resource(text(&q["r"])));
    let apply = |query: Query, ops: &Json| match ops {
        Json::Null => query,
        ops => items(ops).iter().fold(query, |query, op| apply(query, op, l)),
    };
    query = apply(query, &q["before"]);
    if let Some(action) = q["a"].as_str() {
        let args = match decode(&q["args"], l) {
            Value::Map(args) => (*args).clone(),
            _ => Map::new(),
        };
        query = query.for_read(action, args, options(q, l));
    }
    apply(query, &q["ops"])
}

fn apply(query: Query, op: &Json, l: Layer) -> Query {
    let arg = &op[1];
    match text(&op[0]) {
        "filter" => query.filter(FilterInput::from(decode(arg, l))),
        "filter_input" => query.filter_input(FilterInput::from(decode(arg, l))),
        "sort" => query.sort(sort(arg, l)),
        "sort_first" => query.sort_first(sort(arg, l)),
        "sort_input" => query.sort_input(match arg {
            Json::String(text) => UntrustedSort::from(text),
            list => {
                let input = |name: &Json| SortInputItem {
                    field: SortField::Input(text(name).to_owned()),
                    order: SortOrder::Asc,
                };
                UntrustedSort(SortInput(items(list).iter().map(input).collect()))
            }
        }),
        "distinct" => query.distinct(sort(arg, l)),
        "distinct_sort" => query.distinct_sort(sort(arg, l)),
        "select" => query.select_fields(&atoms(arg)),
        "select_only" => query.select_only(&atoms(arg)),
        "ensure_selected" => query.ensure_selected_fields(&atoms(arg)),
        "deselect" => query.deselect_fields(&atoms(arg)),
        "limit" => query.limit(count(arg)),
        "offset" => query.offset(count(arg)),
        "load" => query.load(load(arg, l)),
        "page" => query.page(page(arg, l)),
        "tenant" => query.set_tenant(decode(arg, l)),
        "as_of" => query.as_of(AsOf::from(decode(arg, l))),
        "context" => match decode(arg, l) {
            Value::Map(context) => query.set_context((*context).clone()),
            _ => query,
        },
        "unset" => {
            let parts: Vec<QueryPart> =
                items(arg).iter().map(|part| query_part(text(part))).collect();
            query.unset(&parts)
        }
        "load_as" => {
            let args = match decode(&op[3], l) {
                Value::Map(args) => (*args).clone(),
                _ => Map::new(),
            };
            query.load_calculation_as(text(arg), decode(&op[2], l), args, ())
        }
        "aggregate" => {
            let kind = AggregateKind::parse(text(&op[2]))
                .unwrap_or(AggregateKind::Custom("string".into()));
            let mut opts = aggregate_opts(&op[4], l);
            let path: Vec<&str> = match &op[3] {
                Json::String(resource) => {
                    opts.resource = Some(l.resource(resource));
                    vec![]
                }
                path => items(path).iter().map(text).collect(),
            };
            query.aggregate(decode(arg, l), kind, &path, opts)
        }
        "calculate" => {
            query.calculate(decode(arg, l), Atom::new(text(&op[2])), expr(&op[3], l), Map::new())
        }
        "combination_of" => {
            query.combination_of(items(arg).iter().map(|part| combination(part, l)).collect())
        }
        op => panic!("unknown operation: {op}"),
    }
}
fn query_part(name: &str) -> QueryPart {
    match name {
        "filter" => QueryPart::Filter,
        "sort" => QueryPart::Sort,
        "limit" => QueryPart::Limit,
        "offset" => QueryPart::Offset,
        "load" => QueryPart::Load,
        "select" => QueryPart::Select,
        "distinct" => QueryPart::Distinct,
        "page" => QueryPart::Page,
        name => panic!("unknown part: {name}"),
    }
}
fn combination(json: &Json, l: Layer) -> Combination {
    let mut part = Combination::new(match text(&json["type"]) {
        "base" => CombinationType::Base,
        "union" => CombinationType::Union,
        "union_all" => CombinationType::UnionAll,
        "except" => CombinationType::Except,
        _ => CombinationType::Intersect,
    });
    for (name, option) in json.as_object().unwrap() {
        match name.as_str() {
            "filter" => part.filter = Some(Expr::value(decode(option, l))),
            "sort" => part.sort = Some(sort(option, l)),
            "limit" => part.limit = Some(count(option)),
            "offset" => part.offset = Some(count(option)),
            "select" => part.select = Some(atoms(option)),
            "calculations" => {
                for c in items(option) {
                    part.calculations.insert(Atom::new(text(&c[0])), calc(&c[2], &c[1], l));
                }
            }
            _ => {}
        }
    }
    part
}
fn calc(json: &Json, type_: &Json, l: Layer) -> QueryCalculation {
    ash::expr::calc(expr(json, l), type_.as_str().map(TypeRef::from)).unwrap()
}

fn sort(json: &Json, l: Layer) -> SortInput {
    let item = |item: &Json| {
        let field = match &item[0] {
            Json::String(_) => SortInputItem::from(text(&item[0])).field,
            field if !field["expr"].is_null() => {
                SortField::Calculation(Arc::new(calc(&field["expr"], &field["type"], l)))
            }
            field => {
                let Value::Map(args) = decode(&field["args"], l) else { panic!("no arguments") };
                let name = Atom::new(text(&field["calc"]));
                SortField::Name { path: vec![], name, args: Some((*args).clone()) }
            }
        };
        let order = item[1].as_str().map(|order| SortOrder::parse(order).unwrap());
        SortInputItem { field, order: order.unwrap_or_default() }
    };
    SortInput(items(json).iter().map(item).collect())
}

pub fn load(json: &Json, l: Layer) -> LoadStatement {
    let item = |item: &Json| {
        let Json::Array(pair) = item else { return LoadItem::field(text(item)) };
        let (name, how) = (Atom::new(text(&pair[0])), &pair[1]);
        if !how["q"].is_null() {
            return LoadItem::from((name, query(&how["q"], l)));
        }
        let mut item = LoadItem::field(name);
        if let LoadItem::Field { args, nested, .. } = &mut item {
            if let Value::Map(map) = decode(&how["args"], l) {
                *args = Some((*map).clone());
            }
            if !how["load"].is_null() {
                *nested = load(&how["load"], l);
            }
        }
        item
    };
    LoadStatement(items(json).iter().map(item).collect())
}

/// A custom aggregate, which the data layers in memory do not know.
struct Longest;
impl CustomAggregate for Longest {
    fn describe(&self) -> String {
        "Longest".into()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn aggregate_opts(json: &Json, l: Layer) -> AggregateOpts {
    let mut opts = AggregateOpts::new();
    for (name, option) in json.as_object().unwrap() {
        match name.as_str() {
            "field" => opts = opts.field(text(option)),
            "uniq?" => opts.uniq = option == true,
            "include_nil?" => opts.include_nil = option == true,
            "default" => opts.default = Some(decode(option, l)),
            "authorize?" => opts.authorize = option.as_bool(),
            "read_action" => opts.read_action = Some(Atom::new(text(option))),
            "expr" => opts.expr = Some(expr(option, l)),
            "expr_type" => opts.expr_type = Some((text(option).into(), Keyword::new())),
            "arguments" => {
                let Value::Map(arguments) = decode(option, l) else {
                    panic!("arguments are a map")
                };
                opts.arguments = (*arguments).clone();
            }
            "type" => opts.type_ = Some(text(option).into()),
            "implementation" => opts.implementation = Some(Arc::new(Longest)),
            "join_filters" => {
                let filter = |pair: &Json| (atoms(&pair[0]), Expr::value(decode(&pair[1], l)));
                opts.join_filters = items(option).iter().map(filter).collect();
            }
            "query" if !option["r"].is_null() => opts.query = Some(Box::new(query(option, l))),
            "query" => {
                for (name, option) in option.as_object().unwrap() {
                    match name.as_str() {
                        "filter" => opts.filter = Some(Expr::value(decode(option, l))),
                        "sort" => opts.sort = Some(sort(option, l)),
                        name => panic!("unknown option: {name}"),
                    }
                }
            }
            name => panic!("unknown option: {name}"),
        }
    }
    opts
}

fn page(json: &Json, l: Layer) -> PageOpts {
    PageOpts::from_value(&decode(json, l)).unwrap()
}

pub fn options(request: &Json, l: Layer) -> Opts {
    let mut opts = Opts::new();
    let Some(options) = request["opts"].as_object() else { return opts };
    let strategy = |name: &Json| match text(name) {
        "keyset" => StreamStrategy::Keyset,
        "offset" => StreamStrategy::Offset,
        _ => StreamStrategy::FullRead,
    };
    let map = |json: &Json| match decode(json, l) {
        Value::Map(map) => Some((*map).clone()),
        _ => None,
    };
    for (name, option) in options {
        match name.as_str() {
            "load" => opts.load = Some(load(option, l)),
            "page" => opts.page = Some(page(option, l)),
            "tenant" => opts = opts.tenant(decode(option, l)),
            "actor" => opts = opts.actor(decode(option, l)),
            "as_of" => opts.as_of = Some(AsOf::from(decode(option, l))),
            "authorize?" => opts.authorize = option.as_bool(),
            "lazy?" => opts.lazy = option.as_bool(),
            "reuse_values?" => opts.reuse_values = option.as_bool(),
            "strict?" => opts.strict = option.as_bool(),
            "error?" | "not_found_error?" => opts.not_found_error = option.as_bool(),
            "field" => opts.field = Some(Atom::new(text(option))),
            "action" => opts.action = Some(Atom::new(text(option))),
            "uniq?" => opts.uniq = option.as_bool(),
            "include_nil?" => opts.include_nil = option.as_bool(),
            "default" => opts.default_value = Some(decode(option, l)),
            "batch_size" => opts.batch_size = Some(count(option)),
            "stream_with" => opts.stream_with = Some(strategy(option)),
            "allow_stream_with" => opts.allow_stream_with = Some(strategy(option)),
            "args" => opts.args = map(option),
            "refs" => opts.refs = map(option),
            name => panic!("unknown option: {name}"),
        }
    }
    opts
}
