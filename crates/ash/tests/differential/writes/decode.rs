//! Input and options, read like `Diff.Decode` in `tools/differential/writes/run.exs` does it.

use super::domain::Detail;
use super::run::Run;
use ash::data_layer::LockType;
use ash::opts::{BulkTransaction, StreamStrategy};
use ash::prelude::*;
use ash::resource::{Accept, AuthorizeWith, BulkStrategy, UpsertFields};
use ash::sort::SortOrder;
use serde_json::Value as Json;

pub fn value(json: &Json, run: &Run) -> Value {
    match json {
        Json::Null => Value::Nil,
        Json::Bool(value) => (*value).into(),
        Json::Number(number) => match number.as_i64() {
            Some(value) => value.into(),
            None => number.as_f64().expect("a number").into(),
        },
        Json::String(text) => match text.strip_prefix(':') {
            Some(name) => Value::atom(name),
            None => text.as_str().into(),
        },
        Json::Array(items) => Value::list(items.iter().map(|item| value(item, run))),
        Json::Object(object) => {
            if object.len() == 1
                && let Some((tag, content)) = object.iter().next()
                && let Some(tag) = tag.strip_prefix('$')
            {
                return tagged(tag, content, run);
            }
            let pairs = object.iter();
            Value::map(pairs.map(|(key, item)| (Value::str(key), value(item, run))).collect())
        }
    }
}
fn tagged(tag: &str, content: &Json, run: &Run) -> Value {
    let text = || content.as_str().expect("a text");
    let items = || content.as_array().expect("a list");
    match tag {
        "dec" => Value::decimal(text().parse::<bigdecimal::BigDecimal>().expect("a decimal")),
        "ci" => Value::ci_string(text()),
        "date" => Value::Date(text().parse().expect("a date")),
        "at" => Value::DateTime(text().parse().expect("a time")),
        "map" => {
            let pair = |pair: &Json| (value(&pair[0], run), value(&pair[1], run));
            Value::map(items().iter().map(pair).collect())
        }
        "kw" => Value::keyword(keyword(content, run)),
        "tuple" => Value::tuple(items().iter().map(|item| value(item, run))),
        "expr" => Value::expr(expression(text())),
        "record" => Value::from(run.record(content)),
        "detail" => {
            let fields = value(content, run).as_map().expect("fields").clone();
            Value::from(Record::build(Detail, fields))
        }
        other => panic!("unknown tag {other}"),
    }
}
pub fn keyword(json: &Json, run: &Run) -> Keyword {
    let pairs = json.as_array().expect("a list of pairs").iter();
    Keyword(pairs.map(|pair| (name(&pair[0]), value(&pair[1], run))).collect())
}
pub fn name(json: &Json) -> Atom {
    let text = json.as_str().expect("a name");
    Atom::new(text.strip_prefix(':').unwrap_or(text))
}
/// Names, or `{"$kw": [[name, ":asc"], ..]}`.
pub fn sort(json: &Json) -> Vec<(Atom, SortOrder)> {
    if let Some(pairs) = json["$kw"].as_array() {
        let order = |order: &Json| match order.as_str() {
            Some(":desc") => SortOrder::Desc,
            _ => SortOrder::Asc,
        };
        return pairs.iter().map(|pair| (name(&pair[0]), order(&pair[1]))).collect();
    }
    names(json).into_iter().map(|name| (name, SortOrder::Asc)).collect()
}
pub fn names(json: &Json) -> Vec<Atom> {
    match json {
        Json::Array(items) => items.iter().map(name).collect(),
        one => vec![name(one)],
    }
}
pub fn map(json: &Json, run: &Run) -> Map {
    if json.is_null() {
        return Map::new();
    }
    value(json, run).as_map().expect("a map").clone()
}

pub fn expression(name: &str) -> Expr {
    match name {
        "qty+1" => expr!(qty + 1),
        "qty*2" => expr!(qty * 2),
        "qty-60" => expr!(qty - 60),
        "7" => expr!(3 + 4),
        "name<>x" => expr!(name <> "x"),
        "nil" => Expr::Value(Value::Nil),
        "active" => expr!(active),
        "active==true" => expr!(active == true),
        "qty>10" => expr!(qty > 10),
        "count>0" => expr!(count > 0),
        "qty<50" => expr!(qty < 50),
        "false" => Expr::Value(false.into()),
        "kind==a" => expr!(kind == :a),
        "id in 1,2,3" => expr!(id in [1, 2, 3]),
        "state==open" => expr!(state == :open),
        "hidden==false" => expr!(hidden == false),
        "upsert qty" => expr!(upsert_conflict(:qty) > 10),
        "error" => expr!(error(InvalidAttribute, %{field: :qty, message: "from the filter"})),
        other => panic!("unknown expression {other}"),
    }
}

fn context(json: &Json, run: &Run) -> Map {
    let entries = json.as_object().expect("a context").iter();
    entries
        .map(|(key, item)| {
            let item = match key.as_str() {
                "shared" => {
                    let shared = item.as_object().expect("a map").iter();
                    let shared =
                        shared.map(|(key, item)| (Value::atom(key.as_str()), value(item, run)));
                    Value::map(shared.collect())
                }
                _ => value(item, run),
            };
            (Value::atom(key.as_str()), item)
        })
        .collect()
}
/// A value that is an expression, or that stands for itself.
fn expr(json: &Json, run: &Run) -> Expr {
    Expr::from(value(json, run))
}

pub fn options(json: &Json, run: &Run) -> Opts {
    let mut opts = Opts::new();
    let Some(options) = json.as_object() else { return opts };
    for (name, json) in options {
        let text = json.as_str().map(|text| text.strip_prefix(':').unwrap_or(text));
        let flag = || json.as_bool().unwrap_or_else(|| panic!("{name} has to be a boolean"));
        let size = || json.as_u64().unwrap_or_else(|| panic!("{name} has to be a number")) as usize;
        let read = || match text {
            Some("filter") => AuthorizeWith::Filter,
            _ => AuthorizeWith::Error,
        };
        opts = match name.as_str() {
            "actor" => opts.actor(value(json, run)),
            "tenant" => opts.tenant(value(json, run)),
            "authorize?" => opts.authorize(flag()),
            "authorize_with" => opts.authorize_with(read()),
            "authorize_query?" => opts.authorize_query(flag()),
            "context" => opts.context(context(json, run)),
            "skip_unknown_inputs" => match json.as_array().map(Vec::as_slice) {
                _ if text == Some("*") => opts.skip_unknown_inputs(Accept::All),
                Some([one]) if one == ":*" => opts.skip_unknown_inputs(Accept::All),
                _ => opts.skip_unknown_inputs(Accept::Names(names(json))),
            },
            "load" => opts.load(names(json)),
            "select" => Opts { select: Some(names(json)), ..opts },
            "private_arguments" => {
                let arguments = json.as_object().expect("arguments").iter();
                let arguments: Map = arguments
                    .map(|(key, item)| (Value::atom(key.as_str()), value(item, run)))
                    .collect();
                opts.private_arguments(arguments)
            }
            "return_notifications?" => opts.return_notifications(flag()),
            "rollback_on_error?" => opts.rollback_on_error(flag()),
            "notification_metadata" => opts.notification_metadata(map(json, run)),
            "upsert?" => opts.upsert(flag()),
            "upsert_identity" => opts.upsert_identity(self::name(json)),
            "upsert_fields" => opts.upsert_fields(upsert_fields(json)),
            "upsert_condition" => opts.upsert_condition(expr(json, run)),
            "return_skipped_upsert?" => opts.return_skipped_upsert(flag()),
            "touch_update_defaults?" => opts.touch_update_defaults(flag()),
            "atomic_upgrade?" => opts.atomic_upgrade(flag()),
            "return_destroyed?" => opts.return_destroyed(flag()),
            "read_action" => opts.read_action(self::name(json)),
            "assume_casted?" => opts.assume_casted(flag()),
            "return_records?" => opts.return_records(flag()),
            "return_errors?" => opts.return_errors(flag()),
            "return_stream?" => opts,
            "return_nothing?" => opts.return_nothing(flag()),
            "stop_on_error?" => opts.stop_on_error(flag()),
            "sorted?" => opts.sorted(flag()),
            "notify?" => opts.notify(flag()),
            "batch_size" => opts.batch_size(size()),
            "stream_batch_size" => opts.stream_batch_size(size()),
            "max_concurrency" => opts.max_concurrency(size()),
            "lock" => opts.lock(LockType::from(text.expect("a lock"))),
            "transaction" => opts.transaction(match text {
                Some("all") => BulkTransaction::All,
                Some("batch") => BulkTransaction::Batch,
                _ => BulkTransaction::None,
            }),
            "strategy" => {
                let strategies: Vec<BulkStrategy> = names(json)
                    .iter()
                    .map(|name| match name.as_str() {
                        "atomic" => BulkStrategy::Atomic,
                        "atomic_batches" => BulkStrategy::AtomicBatches,
                        _ => BulkStrategy::Stream,
                    })
                    .collect();
                opts.strategy(&strategies)
            }
            "allow_stream_with" => opts.allow_stream_with(stream_strategy(text)),
            "stream_with" => opts.stream_with(stream_strategy(text)),
            "atomic_update" => {
                let updates = json.as_object().expect("a map").iter();
                opts.atomic_update(
                    updates.map(|(name, json)| (Atom::new(name), expr(json, run))).collect(),
                )
            }
            "filter" => opts.filter(expr(json, run)),
            "resource" => opts.resource(run.resource(self::name(json).as_str())),
            other => panic!("unknown option {other}"),
        };
    }
    opts
}
fn stream_strategy(text: Option<&str>) -> StreamStrategy {
    match text {
        Some("keyset") => StreamStrategy::Keyset,
        Some("offset") => StreamStrategy::Offset,
        _ => StreamStrategy::FullRead,
    }
}
fn upsert_fields(json: &Json) -> UpsertFields {
    match json {
        Json::String(text) if text == ":replace_all" => UpsertFields::ReplaceAll,
        Json::Object(object) => {
            let items = object["$tuple"].as_array().expect("a tuple");
            match items[0].as_str() {
                Some(":replace") => UpsertFields::Replace(names(&items[1])),
                _ => UpsertFields::ReplaceAllExcept(names(&items[1])),
            }
        }
        names => UpsertFields::Fields(self::names(names)),
    }
}
