//! What calls the `modify_query` of an action, see `tools/differential/queries/modify_query.exs`.

use ash::BulkStatus;
use ash::data_layer::{self, DlQuery};
use ash::opts::StreamStrategy;
use ash::page::{Page, PageOpts, Results};
use ash::prelude::*;
use ash::query::{AggregateOpts, Combination, CombinationType};
use ash::resource::{AggregateKind, BulkStrategy};
use ash::sort::SortOrder;
use serde_json::{Value as Json, json};
use std::sync::{Mutex, PoisonError};

/// What `modify_query` does, and the queries it was called with.
static MODIFY: Mutex<(&str, Vec<String>)> = Mutex::new(("nothing", vec![]));

fn modify(query: &Query, data_layer_query: DlQuery) -> ash::Result<DlQuery> {
    let mut state = MODIFY.lock().unwrap_or_else(PoisonError::into_inner);
    let limit = query.limit.map_or("-".into(), |limit| limit.to_string());
    let action = query.action.as_ref().unwrap().name;
    let sort = query.sort.len();
    state.1.push(format!("{action} limit {limit} offset {} sort {sort}", query.offset));
    let how = state.0;
    drop(state);
    let resource = query.resource;
    match how {
        "nothing" => Ok(data_layer_query),
        "limits" => Ok(data_layer::limit(data_layer_query, Some(1), resource)?),
        "filters" => {
            let filter = ash::Filter::parse(resource, expr!(id > 2))?;
            Ok(data_layer::filter(data_layer_query, Some(&filter), resource)?)
        }
        _ => Err("refused".into()),
    }
}

domain! {
    pub Modified, name: "M.Domain";
    resources { resource Post  resource Comment }
}
resource! {
    pub Post, domain: Modified, data_layer: Ets, name: "M.Post";
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :n, :integer, public?: true
    }
    relationships {
        has_many :comments, Comment, read_action: :modified, public?: true
        has_many :two_comments, Comment {
            read_action :modified
            destination_attribute :post_id
            sort id: :desc
            limit 2
        }
        has_one :last_comment, Comment {
            from_many? true
            read_action :modified
            destination_attribute :post_id
            sort id: :desc
        }
    }
    aggregates {
        count :comment_count, :comments
        sum :comment_sum, :comments, :n
    }
    actions { defaults [:read, :destroy, create: :*, update: :*] }
}
fn nine(changeset: Changeset, _: &Context) -> Changeset {
    changeset.force_change_attribute("n", 9)
}
resource! {
    pub Comment, domain: Modified, data_layer: Ets, name: "M.Comment";
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :n, :integer, public?: true
    }
    relationships {
        belongs_to :post, Post, attribute_type: :integer, public?: true, attribute_public?: true
    }
    calculations { calculate :double, :integer, expr(n * 2), public?: true }
    actions {
        defaults [:destroy, create: :*, update: :*]
        read :read {
            primary? true
            pagination { keyset? true  offset? true  required? false  countable true }
        }
        read :modified {
            pagination { keyset? true  offset? true  required? false  countable true }
            modify_query modify
        }
        update :bump { change atomic_update(:n, expr(n + 1)) }
        update :slow_bump { require_atomic? false  change nine }
    }
}

fn encode(record: &Record) -> String {
    let loaded = |name: &str| {
        let value = match record.value(name) {
            Value::NotLoaded(_) => return String::new(),
            Value::Record(record) => json!(encode(&record)),
            Value::List(records) => records
                .iter()
                .map(|record| match record {
                    Value::Record(record) => json!(encode(record)),
                    other => json!(format!("{other:?}")),
                })
                .collect(),
            value => match value.as_page() {
                Some(page) => page_of(page),
                None => value_of(&value),
            },
        };
        format!(" {name} {value}")
    };
    let id = record.value("id");
    if record.resource == Post::resource() {
        let names = ["comments", "two_comments", "last_comment", "comment_count", "comment_sum"];
        return format!("post {id}{}", names.map(loaded).concat());
    }
    format!("{id}:{}{}{}", record.value("n"), loaded("double"), loaded("post"))
}
fn all(records: &[Record]) -> Json {
    records.iter().map(encode).collect()
}
fn page_of(page: &Page) -> Json {
    json!({ "count": page.count, "more": page.more, "results": all(page) })
}
fn value_of(value: &Value) -> Json {
    serde_json::to_value(value).unwrap()
}
fn results(results: Results) -> ash::Result<Json> {
    Ok(match results {
        Results::Page(page) => page_of(&page),
        results => all(&results.into_records()),
    })
}
fn bulk(mut result: ash::BulkResult) -> ash::Result<Json> {
    let records = result.records.as_mut().map(|records| {
        records.sort_by_key(|record| record.value("id").as_int());
        all(records)
    });
    let status = match result.status {
        BulkStatus::Success => "success",
        BulkStatus::PartialSuccess => "partial_success",
        BulkStatus::Error => "error",
    };
    let errors = result.errors.map_or(0, |errors| errors.len());
    Ok(json!({ "status": status, "records": records, "errors": errors }))
}

fn run(operation: &str) -> ash::Result<Json> {
    let comment = Comment::resource();
    let plain = || Query::new(comment).for_read("modified", map! {}, ());
    let query = || plain().sort("id");
    let page = |page: PageOpts| results(ash::read(query(), Opts::new().page(page))?);
    let one = |record: Option<Record>| Ok(record.map_or(Json::Null, |r| encode(&r).into()));
    let load = |load: LoadStatement| {
        let posts = ash::read(Query::new(Post::resource()).sort("id"), ())?.into_records();
        Ok(all(&ash::load(posts, load, ())?))
    };
    let load_query = |query: Query| {
        let comments = ash::read(Query::new(comment).sort("id"), ())?.into_records();
        Ok(all(&ash::load_query(comments, query, ())?))
    };
    let stream = |strategy| {
        let opts = Opts::new().stream_with(strategy).batch_size(2);
        let records: ash::Result<Vec<Record>> = ash::stream(query(), opts)?.collect();
        Ok(all(&records?))
    };
    let posts = |filter: Expr| {
        results(ash::read(Query::new(Post::resource()).filter(filter).sort("id"), ())?)
    };
    let opts = || Opts::new().return_records(true).return_errors(true);
    let batches = || opts().strategy(&[BulkStrategy::Stream]);
    let aggregate = |query: Query, aggregates: Vec<(&str, AggregateKind, AggregateOpts)>| {
        let aggregates = aggregates.into_iter().map(|(name, kind, opts)| (name.into(), kind, opts));
        Ok(value_of(&Value::map(ash::aggregate(query, aggregates.collect(), ())?)))
    };
    let count = || ("c", AggregateKind::Count, AggregateOpts::new());
    match operation {
        "read" => results(ash::read(query(), ())?),
        "read a query without an action" => {
            results(ash::read(Query::new(comment).sort("id"), opts! { action: "modified" })?)
        }
        "limit and offset" => results(ash::read(query().limit(3).offset(1), ())?),
        "offset page" => page(PageOpts::new().limit(2).offset(1)),
        "counted offset page" => page(PageOpts::new().limit(2).offset(1).count(true)),
        "counted keyset page" => page(PageOpts::new().limit(2).count(true)),
        "read_one" => one(ash::read_one(query().filter(expr!(id == 3)), ())?),
        "read_one of many" => one(ash::read_one(query(), ())?),
        "read_first" => one(ash::read_first(query(), ())?),
        "get" => one(Some(ash::get(comment, 3, opts! { action: "modified" })?)),
        "get another" => one(ash::get_optional(comment, 1, opts! { action: "modified" })?),
        "count" => Ok(json!(ash::count(query(), ())?)),
        "exists" => Ok(json!(ash::exists(query(), ())?)),
        "sum" => Ok(value_of(&ash::sum(query(), "n", ())?)),
        "list" => Ok(value_of(&Value::list(ash::list(query(), "n", ())?))),
        "first" => Ok(value_of(&ash::first(query(), "id", ())?)),
        "aggregate" => aggregate(
            plain(),
            vec![count(), ("m", AggregateKind::Max, AggregateOpts::new().field("n"))],
        ),
        "aggregate of a limited query" => aggregate(plain().sort("id").limit(3), vec![count()]),
        "stream by keyset" => stream(StreamStrategy::Keyset),
        "stream by offset" => stream(StreamStrategy::Offset),
        "stream at once" => stream(StreamStrategy::FullRead),
        "distinct" => results(ash::read(query().distinct("post_id"), ())?),
        "calculation in the filter" => results(ash::read(query().filter(expr!(double > 4)), ())?),
        "load a calculation" => results(ash::read(query().load("double"), ())?),
        "load on records" => load_query(plain().load("double")),
        "load on records again" => load_query(plain().load(load![n, post: comment_count])),
        "load a relationship" => load("comments".into()),
        "load a limited relationship" => load("two_comments".into()),
        "load the last one" => load("last_comment".into()),
        "load with a query" => {
            let comments = Query::new(comment).sort([("id", SortOrder::Desc)]).limit(1);
            load(load![comments: (comments)])
        }
        "load a page" => {
            let page = PageOpts::new().limit(1).count(true);
            load(load![comments: (Query::new(comment).sort("id").page(page))])
        }
        "load an aggregate" => load(load![comment_count, comment_sum]),
        "aggregate in a filter" => posts(expr!(comment_count > 0)),
        "exists in a filter" => posts(expr!(exists(comments, n > 1))),
        "relationship in a filter" => posts(expr!(comments.n > 1)),
        "bulk update" => bulk(ash::bulk_update(query(), "bump", map! {}, opts())),
        "bulk update in batches" => {
            bulk(ash::bulk_update(query(), "slow_bump", map! {}, batches()))
        }
        "bulk destroy" => bulk(ash::bulk_destroy(query(), "destroy", map! {}, opts())),
        "bulk destroy in batches" => {
            bulk(ash::bulk_destroy(query(), "destroy", map! {}, batches()))
        }
        "data_layer_query" => {
            let read = ash::data_layer_query(query(), ())?;
            Ok(all(&data_layer::run_query(read.query, comment).map_err(|error| error.error)?))
        }
        "query for the data layer" => {
            let query = query().data_layer_query()?;
            Ok(all(&data_layer::run_query(query, comment).map_err(|error| error.error)?))
        }
        "combination" => {
            let part = |type_, n: i64| {
                let mut part = Combination::new(type_);
                part.filter = Some(expr!(n == ^n));
                part
            };
            let parts = vec![part(CombinationType::Base, 1), part(CombinationType::Union, 3)];
            results(ash::read(plain().combination_of(parts).sort("id"), ())?)
        }
        "prepared, but not run" => Ok(json!(ash::can(query(), Value::Nil, ())?)),
        name => panic!("unknown operation: {name}"),
    }
}

/// Makes the same records before every operation.
fn seed() {
    for resource in [Post::resource(), Comment::resource()] {
        for record in ash::read(resource, ()).unwrap().into_records() {
            ash::destroy(&record, ()).unwrap();
        }
    }
    for id in 1..=2 {
        ash::create_input(Post::resource(), map! { id: id, n: id }, ()).unwrap();
    }
    for id in 1..=5 {
        let input = map! { id: id, n: id % 4, post_id: id % 2 + 1 };
        ash::create_input(Comment::resource(), input, ()).unwrap();
    }
}

#[test]
fn modify_query_is_called_for_the_same_queries() {
    crate::configure();
    let mut differences = vec![];
    for line in include_str!("modify_query.jsonl").lines() {
        let (name, how, expected): (String, String, Json) = serde_json::from_str(line).unwrap();
        seed();
        let how = ["nothing", "limits", "filters", "fails"].into_iter().find(|h| *h == how);
        *MODIFY.lock().unwrap() = (how.unwrap(), vec![]);
        let result = run(&name).unwrap_or_else(|error| {
            let error = ash::error::to_error_class(error);
            let errors = error.errors().iter().map(|error| match error.name() {
                name if name.ends_with("UnknownError") => error.message_text(),
                name => name.rsplit('.').next().unwrap().to_owned(),
            });
            json!({ "error": errors.collect::<Vec<_>>() })
        });
        let mut calls = MODIFY.lock().unwrap().1.clone();
        let mut expected_calls: Vec<String> =
            serde_json::from_value(expected["calls"].clone()).unwrap();
        let mut expected = expected["result"].clone();
        // The original aggregates twice, for one record after the other, and counts the records
        // before it reads a page.
        for calls in [&mut calls, &mut expected_calls] {
            calls.sort();
            calls.dedup();
        }
        if how == Some("fails") {
            calls.clear();
            expected_calls.clear();
            // It raises some of these errors, and crashes because of one.
            if expected.get("raised").is_some() {
                expected = json!({ "error": ["refused"] });
            }
        }
        let expected = json!({ "calls": expected_calls, "result": expected });
        let actual = json!({ "calls": calls, "result": result });
        if actual != expected {
            differences.push(format!(
                "{name}, {}\n  original: {expected}\n  here:     {actual}",
                how.unwrap()
            ));
        }
    }
    assert!(differences.is_empty(), "{} differ:\n{}", differences.len(), differences.join("\n"));
}
