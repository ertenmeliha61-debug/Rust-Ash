//! Reading and changing records. All of it goes through [`Api`], as whoever asks.

use crate::{Pages, schema};
use ash::http::RequestScope;
use ash::manifest::{Action, TypeKind};
use ash::resource::ActionType;
use ash::{Atom, Map, Value};
use ash_api::{Api, Call, ClientError, Exposed, List, Problem, Reply, Selection};
use serde::Deserialize;
use serde_json::{Map as JsonMap, Value as Json, json};

type Fields = JsonMap<String, Json>;

/// `web/src/lib/api.ts` is the contract with the page, also for the other calls.
#[derive(Deserialize)]
pub(crate) struct ListWanted {
    resource: String,
    /// The read action. The primary one when nothing is said.
    view: Option<String>,
    filter: Option<Json>,
    /// A part of a name.
    search: Option<String>,
    /// `-inserted_at,name`
    sort: Option<String>,
    /// The fields to show. All when nothing is said.
    fields: Option<Vec<String>>,
    /// 0 for the first page. For views without pages by number, `after` and `before` say which one it is.
    #[serde(default)]
    page: usize,
    size: Option<usize>,
    after: Option<String>,
    before: Option<String>,
}
#[derive(Deserialize)]
pub(crate) struct RecordWanted {
    resource: String,
    key: Fields,
}
#[derive(Deserialize)]
pub(crate) struct CallWanted {
    pub resource: String,
    pub action: String,
    pub key: Option<Fields>,
    #[serde(default)]
    pub input: Fields,
}

pub(crate) fn resource<'a>(pages: &'a Pages, id: &str) -> Result<&'a Exposed, ClientError> {
    let mut all = pages.admin.api.resources().iter();
    all.find(|exposed| exposed.resource.name().as_str() == id).ok_or_else(ClientError::not_found)
}

pub(crate) fn list(
    pages: &Pages,
    scope: RequestScope,
    wanted: ListWanted,
) -> Result<Json, ClientError> {
    let api = &pages.admin.api;
    let exposed = resource(pages, &wanted.resource)?;
    let action = schema::view_named(exposed, wanted.view.as_deref());
    let action = action.ok_or_else(ClientError::not_found)?;
    let sort = wanted.sort.filter(|sort| !sort.is_empty());
    for field in sort.iter().flat_map(|sort| sort.split(',')) {
        check_path(api, exposed, field.trim_start_matches(['-', '+']))?;
    }
    if let Some(filter) = &wanted.filter {
        check_filter(api, exposed, filter)?;
    }
    let paging = action.pagination.as_ref();
    let by_offset = paging.is_none_or(|paging| paging.offset || !paging.keyset);
    let size = wanted.size.unwrap_or(25).clamp(1, 100);
    let mut call = Call::new(exposed.resource, action.name.as_str());
    call.scope = scope;
    call.selection = schema::selection(api, exposed, wanted.fields.as_deref());
    call.list = List {
        filter: with_search(exposed, wanted.filter, wanted.search.as_deref()),
        sort,
        limit: Some(size),
        offset: by_offset.then(|| wanted.page.saturating_mul(size)),
        after: wanted.after.filter(|_| !by_offset),
        before: wanted.before.filter(|_| !by_offset),
        count: paging.is_some_and(|paging| paging.countable),
        keys: vec![],
    };
    let Reply::Page(page) = api.call_blocking(call)? else {
        return Err(ClientError::not_found());
    };
    Ok(json!({
        "records": page.records,
        "more": page.more,
        "count": page.count,
        "after": page.after,
        "before": page.before,
    }))
}
/// Other records can be found by what is in a sensitive field, even when it is not shown.
fn check_filter(api: &Api, exposed: &Exposed, filter: &Json) -> Result<(), ClientError> {
    match filter {
        Json::Array(all) => all.iter().try_for_each(|one| check_filter(api, exposed, one)),
        Json::Object(fields) => fields.iter().try_for_each(|(name, value)| {
            if ["and", "or", "not"].contains(&name.as_str()) {
                return check_filter(api, exposed, value);
            }
            match schema::safe_field(exposed, name) {
                Some(_) => Ok(()),
                None => check_filter(api, related(api, exposed, name)?, value),
            }
        }),
        _ => Err(unknown("filter")),
    }
}
/// `name`, or `customer.name`.
fn check_path(api: &Api, exposed: &Exposed, path: &str) -> Result<(), ClientError> {
    match path.split_once('.') {
        Some((name, rest)) => check_path(api, related(api, exposed, name)?, rest),
        None => schema::safe_field(exposed, path).map(|_| ()).ok_or_else(|| unknown(path)),
    }
}
fn related<'a>(api: &'a Api, exposed: &'a Exposed, name: &str) -> Result<&'a Exposed, ClientError> {
    let mut all = api.relationships(exposed);
    let found = all.find(|(relationship, _)| relationship.name.as_str() == name);
    found.map(|(_, to)| to).ok_or_else(|| unknown(name))
}
fn unknown(name: &str) -> ClientError {
    ClientError::invalid(Problem::new("unknown_field", "there is no such field").field(name))
}
/// `contains` compares letters as they are, so these are the usual ways to write a text, to try all of them.
pub(crate) fn written(search: &str) -> Vec<String> {
    let mut written = vec![search.to_owned(), search.to_lowercase(), search.to_uppercase()];
    let mut letters = search.chars();
    if let Some(first) = letters.next() {
        let rest = letters.as_str().to_lowercase();
        written.push(first.to_uppercase().chain(rest.chars()).collect());
    }
    written.sort();
    written.dedup();
    written
}
/// The primary key from what a client has sent, and nothing else of it.
pub(crate) fn key_from(names: &[Atom], given: &Fields) -> Result<Map, ClientError> {
    let pair = |name: &Atom| {
        let value = given.get(name.as_str()).filter(|v| v.is_string() || v.is_number())?;
        Some((Value::Atom(*name), Value::from(value.clone())))
    };
    let key: Option<Map> = names.iter().map(pair).collect();
    key.filter(|key| !key.is_empty()).ok_or_else(ClientError::not_found)
}
/// Looks for a text in the names of the records.
fn with_search(exposed: &Exposed, filter: Option<Json>, search: Option<&str>) -> Option<Json> {
    let Some(search) = search.map(str::trim).filter(|search| !search.is_empty()) else {
        return filter;
    };
    let written = written(search);
    let mut any: Vec<Json> = vec![];
    for name in schema::titles(exposed) {
        let Some(field) = schema::safe_field(exposed, name).filter(|field| field.filterable) else {
            continue;
        };
        match field.type_.kind {
            TypeKind::Integer => {
                any.extend(search.parse::<i64>().ok().map(|n| json!({name: {"eq": n}})))
            }
            TypeKind::Atom => {}
            _ => any.extend(written.iter().map(|text| json!({name: {"contains": text}}))),
        }
    }
    if let [key] = &exposed.shape.primary_key[..]
        && let Some(field) = schema::safe_field(exposed, key.as_str())
        && field.type_.kind == TypeKind::Uuid
        && search.len() == 36
    {
        any.push(json!({key.as_str(): {"eq": search}}));
    }
    if any.is_empty() {
        return filter;
    }
    let search = json!({"or": any});
    Some(match filter {
        Some(filter) => json!({"and": [filter, search]}),
        None => search,
    })
}

pub(crate) fn record(
    pages: &Pages,
    scope: RequestScope,
    wanted: RecordWanted,
) -> Result<Json, ClientError> {
    let exposed = resource(pages, &wanted.resource)?;
    read(pages, scope, exposed, wanted.key)
}
pub(crate) fn read(
    pages: &Pages,
    scope: RequestScope,
    exposed: &Exposed,
    key: Fields,
) -> Result<Json, ClientError> {
    let api = &pages.admin.api;
    let action = schema::view_named(exposed, None).ok_or_else(ClientError::not_found)?;
    let mut call = Call::new(exposed.resource, action.name.as_str());
    call.scope = scope;
    call.key = Some(key);
    call.selection = schema::selection(api, exposed, None);
    Ok(json!({"record": api.call_blocking(call)?.into_json()}))
}

/// What to show of the records that a generic action returns.
pub(crate) fn returned(action: &Action) -> Selection {
    let returned = action.returns.as_ref();
    let one = returned.and_then(|type_| type_.item_type.as_deref().or(Some(type_)));
    let resource = one.and_then(|type_| type_.effective_resource());
    resource.map(schema::of_resource).unwrap_or_default()
}
pub(crate) fn call(
    pages: &Pages,
    scope: RequestScope,
    wanted: CallWanted,
) -> Result<Json, ClientError> {
    let api = &pages.admin.api;
    let exposed = resource(pages, &wanted.resource)?;
    let action = exposed.action(&wanted.action).ok_or_else(ClientError::not_found)?;
    let mut call = Call::new(exposed.resource, wanted.action);
    call.scope = scope;
    call.key = wanted.key;
    call.input = wanted.input;
    call.selection = match action.type_ {
        // Only the key of a record that is gone.
        ActionType::Destroy => Selection::default(),
        ActionType::Action => returned(action),
        _ => schema::selection(api, exposed, None),
    };
    Ok(match api.call_blocking(call)? {
        Reply::Record(record) => json!({"record": record}),
        Reply::Deleted(key) => json!({"deleted": key}),
        reply => json!({"value": reply.into_json()}),
    })
}
