//! Calling actions for clients.

use crate::{Api, ClientError, Exposed, Problem, Selection, Status};
use ash::filter::Filter;
use ash::http::RequestScope;
use ash::manifest::Action;
use ash::page::PageOpts;
use ash::resource::ActionType;
use ash::{ActionInput, Atom, Changeset, Map, Opts, Query, Record, Resource, Value, opts};
use serde_json::{Map as JsonMap, Value as Json};

/// One request of a client.
#[derive(Clone, Debug)]
pub struct Call {
    /// Who asks. Never take it from the input of a client.
    pub scope: RequestScope,
    pub resource: Resource,
    pub action: String,
    /// The primary key of the record: to update or destroy it, or to read only this one.
    pub key: Option<JsonMap<String, Json>>,
    /// The attributes and arguments of the action.
    pub input: JsonMap<String, Json>,
    /// Which records to read. Only for reads without a key.
    pub list: List,
    /// Which fields to return.
    pub selection: Selection,
}
impl Call {
    pub fn new(resource: impl Into<Resource>, action: impl Into<String>) -> Self {
        Call {
            scope: RequestScope::default(),
            resource: resource.into(),
            action: action.into(),
            key: None,
            input: JsonMap::new(),
            list: List::default(),
            selection: Selection::default(),
        }
    }
}
/// Which records to read. All of it can come from a client, except for `keys`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct List {
    /// `{"status": "open", "author": {"name": {"contains": "A"}}, "or": [..]}`
    pub filter: Option<Json>,
    /// `-inserted_at,author.name`
    pub sort: Option<String>,
    /// More than [`Limits::max_page_size`](crate::Limits::max_page_size) counts as that.
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    /// The keyset of the record to start after, see [`Page::after`].
    pub after: Option<String>,
    /// The keyset of the record to end before.
    pub before: Option<String>,
    /// Whether to count all records, for actions that allow it.
    pub count: bool,
    /// When this is not empty, only the records with one of these primary keys are read.
    pub keys: Vec<JsonMap<String, Json>>,
}
/// What an action has returned.
#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    /// A read without a key.
    Page(Page),
    /// A read of one record, a create or an update.
    Record(Json),
    /// A destroy. This is the primary key of the record.
    Deleted(Json),
    /// The result of a generic action.
    Value(Json),
}
impl Reply {
    /// The records of a page, or the record or value.
    pub fn into_json(self) -> Json {
        match self {
            Reply::Page(page) => page.records.into(),
            Reply::Record(json) | Reply::Deleted(json) | Reply::Value(json) => json,
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub records: Vec<Json>,
    /// Whether there are more records in the direction of the page.
    pub more: bool,
    /// To read the records after these: give it as [`List::after`]. `None` when the action has no pages by
    /// keyset.
    pub after: Option<String>,
    /// To read the records before these.
    pub before: Option<String>,
    /// The number of all records, when it was asked for.
    pub count: Option<usize>,
}

impl Api {
    /// Calls an action in a thread for blocking code. A panic is an internal error.
    pub async fn call(&self, call: Call) -> Result<Reply, ClientError> {
        let api = self.clone();
        let result = tokio::task::spawn_blocking(move || api.call_blocking(call)).await;
        result.unwrap_or_else(|error| Err(ClientError::internal(error)))
    }
    /// Calls an action in this thread.
    pub fn call_blocking(&self, call: Call) -> Result<Reply, ClientError> {
        let is_known = call.scope.actor.as_ref().is_some_and(|actor| !actor.is_nil());
        let (resource, name) = (call.resource, call.action.clone());
        let result =
            self.answer(call).map_err(|error| self.without_private(error, resource, &name));
        result.map_err(|error| match error.status {
            Status::Forbidden if !is_known => {
                let problem = Problem::new("unauthenticated", "sign in first");
                ClientError::new(Status::Unauthenticated, problem)
            }
            _ => error,
        })
    }
    /// What is invalid can be a private attribute, such as the tenant in an identity.
    fn without_private(
        &self,
        mut error: ClientError,
        resource: Resource,
        action: &str,
    ) -> ClientError {
        let action = self.of_resource(resource).and_then(|exposed| exposed.action(action));
        let is_input = |name: &str| {
            action.is_some_and(|action| action.inputs.iter().any(|input| input.name == name))
        };
        let is_private = |name: &str| {
            let attribute = Atom::existing(name).and_then(|name| resource.attribute(name));
            attribute.is_some_and(|attribute| !attribute.public)
        };
        // With a path, it is about something else inside of the input.
        let own = |problem: &&mut Problem| problem.code == "invalid" && problem.path.is_empty();
        for problem in error.problems.iter_mut().filter(own) {
            problem.keep_names(|name| is_input(name) || !is_private(name));
        }
        error
    }
    fn answer(&self, call: Call) -> Result<Reply, ClientError> {
        let exposed = self.of_resource(call.resource).ok_or_else(ClientError::not_found)?;
        let action = exposed.action(&call.action).ok_or_else(ClientError::not_found)?;
        self.check_size(&call.selection)?;
        let Call { scope, key, input, list, selection, .. } = call;
        let input = self.input(&action.inputs, input);
        let opts = || {
            let opts = opts! { scope: scope.clone() };
            match self.0.limits.timeout {
                Some(timeout) => opts.timeout(timeout),
                None => opts,
            }
        };
        match (action.type_, key) {
            (ActionType::Read, None) if !action.get => {
                self.list(exposed, action, input, &list, &selection, opts())
            }
            (ActionType::Read, key) => {
                let mut query = self.narrow(self.select(exposed, &selection)?, exposed, &list)?;
                if let Some(key) = key {
                    query = query.filter(is_one_of(exposed, &[key])?);
                }
                let query = query.for_read(action.name, input, opts());
                let record = ash::read_one(query, opts())?.ok_or_else(ClientError::not_found)?;
                Ok(Reply::Record(self.show(&record, &selection)))
            }
            (ActionType::Create, _) => {
                let load = self.wanted(exposed, &selection)?.1;
                let opts = opts().action(action.name).load(load);
                let record = ash::create_input(exposed.resource, input, opts)?;
                Ok(Reply::Record(self.show(&record, &selection)))
            }
            (ActionType::Update, key) => {
                let load = self.wanted(exposed, &selection)?.1;
                let record = self.find(exposed, action, key, opts())?;
                let opts = opts().action(action.name).load(load);
                let record = ash::update_input(&record, input, opts)?;
                Ok(Reply::Record(self.show(&record, &selection)))
            }
            (ActionType::Destroy, key) => {
                let record = self.find(exposed, action, key, opts())?;
                let changeset = Changeset::for_destroy(&record, action.name, input, opts());
                ash::destroy(changeset, opts())?;
                Ok(Reply::Deleted(self.show_value(&record.primary_key().into(), &selection)))
            }
            (ActionType::Action, _) => {
                let input = ActionInput::for_action(exposed.resource, action.name, input, opts());
                let value = ash::run_action(input, opts())?;
                Ok(Reply::Value(self.show_value(&value, &selection)))
            }
        }
    }
    /// The record to change, if the client can read it. An action can say with `atomic_upgrade_with` how to read it.
    fn find(
        &self,
        exposed: &Exposed,
        action: &Action,
        key: Option<JsonMap<String, Json>>,
        opts: Opts,
    ) -> Result<Record, ClientError> {
        let key = key.ok_or_else(ClientError::not_found)?;
        let query = Query::new(exposed.resource).filter(is_one_of(exposed, &[key])?);
        let own = exposed.resource.action(action.name).and_then(|own| own.atomic_upgrade_with);
        let query = match own {
            Some(read) => query.for_read(read, (), opts.clone()),
            None => query,
        };
        ash::read_one(query, opts)?.ok_or_else(ClientError::not_found)
    }
    fn list(
        &self,
        exposed: &Exposed,
        action: &Action,
        input: Map,
        list: &List,
        selection: &Selection,
        opts: Opts,
    ) -> Result<Reply, ClientError> {
        let wrong = |text: &str| ClientError::invalid(Problem::new("invalid_page", text));
        let own_limit = action.pagination.as_ref().and_then(|pagination| pagination.default_limit);
        let mut limit = self.page_size(list.limit.or(own_limit))?;
        let mut query = self.narrow(self.select(exposed, selection)?, exposed, list)?;
        let by_keyset = list.after.is_some() || list.before.is_some();
        let can_count = action.pagination.as_ref().is_some_and(|pagination| pagination.countable);
        if list.count && !can_count {
            return Err(wrong("the records can not be counted"));
        }
        let page = match &action.pagination {
            Some(pagination) => {
                limit = limit.min(pagination.max_page_size.unwrap_or(limit));
                let by_offset = list.offset.is_some() || !pagination.keyset;
                if by_keyset && by_offset || by_offset && !pagination.offset {
                    return Err(wrong("there are no pages like that"));
                }
                Some(PageOpts {
                    limit: Some(limit),
                    offset: by_offset.then(|| list.offset.unwrap_or(0)),
                    after: list.after.clone(),
                    before: list.before.clone(),
                    count: Some(list.count),
                    ..Default::default()
                })
            }
            None if by_keyset => return Err(wrong("there are no pages like that")),
            None => {
                query = query.limit(limit + 1).offset(list.offset.unwrap_or(0));
                None
            }
        };
        let query = query.for_read(action.name, input, opts.clone());
        let opts = match page {
            Some(page) => opts.page(page),
            None => opts,
        };
        let results = ash::read(query, opts)?;
        let page = match results.page() {
            Some(page) => Page {
                more: page.more,
                after: page.results.last().and_then(keyset_of),
                before: page.results.first().and_then(keyset_of),
                count: page.count,
                records: page.results.iter().map(|r| self.show(r, selection)).collect(),
            },
            None => {
                let records = results.into_records();
                Page {
                    more: records.len() > limit,
                    records: records.iter().take(limit).map(|r| self.show(r, selection)).collect(),
                    ..Default::default()
                }
            }
        };
        Ok(Reply::Page(page))
    }
    pub(crate) fn page_size(&self, wanted: Option<usize>) -> Result<usize, ClientError> {
        let limits = &self.0.limits;
        match wanted {
            Some(0) => {
                let problem = Problem::new("invalid_page", "the limit has to be at least 1");
                Err(ClientError::invalid(problem))
            }
            wanted => Ok(wanted.unwrap_or(limits.default_page_size).min(limits.max_page_size)),
        }
    }
    /// Applies the filter, sort and keys.
    pub(crate) fn narrow(
        &self,
        mut query: Query,
        exposed: &Exposed,
        list: &List,
    ) -> Result<Query, ClientError> {
        if let Some(filter) = &list.filter {
            self.check_filter(exposed, filter, 0)?;
            query = query.filter_input(Value::from(filter.clone()));
        }
        if let Some(sort) = list.sort.as_deref().filter(|sort| !sort.trim().is_empty()) {
            if sort.split(',').nth(MAX_SORTS).is_some() {
                let problem = Problem::new("invalid_sort", "there are too many fields to sort by");
                return Err(ClientError::invalid(problem));
            }
            for field in sort.split(',') {
                let path = field.trim().trim_start_matches(['+', '-']);
                self.check_path(exposed, path)?;
            }
            query = query.sort_input(sort);
        }
        if !list.keys.is_empty() {
            query = query.filter(is_one_of(exposed, &list.keys)?);
        }
        Ok(query)
    }
    /// Ash only accepts public fields in a filter of a client. This also refuses relationships to
    /// resources that are not exposed.
    fn check_filter(
        &self,
        exposed: &Exposed,
        filter: &Json,
        depth: usize,
    ) -> Result<(), ClientError> {
        let wrong = |text: &str| ClientError::invalid(Problem::new("invalid_filter", text));
        if depth > self.0.limits.max_depth * 2 {
            return Err(wrong("the filter is too deep"));
        }
        match filter {
            Json::Array(all) => {
                all.iter().try_for_each(|f| self.check_filter(exposed, f, depth + 1))
            }
            Json::Object(fields) => fields.iter().try_for_each(|(name, value)| {
                if ["and", "or", "not"].contains(&name.as_str()) {
                    return self.check_filter(exposed, value, depth + 1);
                }
                if exposed.field(name).is_some() {
                    return Ok(());
                }
                let related = Atom::existing(name).and_then(|name| self.related(exposed, name));
                let related = related.ok_or_else(|| ClientError::unknown_field(name))?;
                self.check_filter(related, value, depth + 1)
            }),
            _ => Err(wrong("the filter has to be an object")),
        }
    }
    fn check_path(&self, exposed: &Exposed, path: &str) -> Result<(), ClientError> {
        let unknown = || ClientError::unknown_field(path);
        let (related, field) = match path.rsplit_once('.') {
            Some((related, field)) => (related.split('.').collect(), field),
            None => (vec![], path),
        };
        let related: Vec<&str> = related;
        if related.len() > self.0.limits.max_depth {
            return Err(unknown());
        }
        let mut current = exposed;
        for name in related {
            let name = Atom::existing(name).ok_or_else(unknown)?;
            current = self.related(current, name).ok_or_else(unknown)?;
        }
        current.field(field).map(|_| ()).ok_or_else(unknown)
    }
}
/// More fields to sort by than anybody needs.
const MAX_SORTS: usize = 16;
fn keyset_of(record: &Record) -> Option<String> {
    ash::page::Page::keyset_of(record).map(str::to_owned)
}
/// The filter for some primary keys. A key that can not be one is not found, like any other that nobody
/// has.
fn is_one_of(exposed: &Exposed, keys: &[JsonMap<String, Json>]) -> Result<Filter, ClientError> {
    let names = &exposed.shape.primary_key;
    let key = |given: &JsonMap<String, Json>| -> Option<Map> {
        let pair = |name: &Atom| {
            let value = given.get(name.as_str()).filter(|v| v.is_string() || v.is_number())?;
            Some((Value::Atom(*name), Value::from(value.clone())))
        };
        names.iter().map(pair).collect()
    };
    let keys: Option<Vec<Value>> = keys.iter().map(|given| key(given).map(Value::from)).collect();
    let keys = keys.filter(|_| !names.is_empty()).ok_or_else(ClientError::not_found)?;
    let any = Map::new().with("or", Value::list(keys));
    Filter::parse(exposed.resource, any).map_err(|_| ClientError::not_found())
}
