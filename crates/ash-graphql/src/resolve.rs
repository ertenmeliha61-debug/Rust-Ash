//! Answers requests: a field of a root type makes one call with everything that is selected below it, and
//! all other fields only take their part of the result.

use crate::defs::{Defs, Known, Source, at, is_missing, list_of, missing};
use crate::names::camel;
use ash::Resource;
use ash::http::RequestScope;
use ash_api::{
    Api, Call, ClientError, Event, List, Problem, Reply, Selected, Selection, Status, Watch,
    Watching,
};
use async_graphql::dynamic::{Field, FieldFuture, FieldValue, ResolverContext, TypeRef};
use async_graphql::parser::types::{self as ast, SelectionSet};
use async_graphql::{Context, Error, ErrorExtensions, Value};
use futures_util::{Stream, stream};
use serde_json::{Map as JsonMap, Value as Json, json};
use std::borrow::Cow;
use std::collections::VecDeque;
use std::convert::Infallible;
use std::sync::Arc;
use tokio::sync::Semaphore;

/// A problem as an error of GraphQL.
pub(crate) fn error_of(problem: Problem) -> Error {
    // Paths and fields have the names of Ash.
    let shown = |name: &str| name.split('.').map(camel).collect::<Vec<_>>().join(".");
    Error::new(&problem.message).extend_with(|_, extensions| {
        extensions.set("code", problem.code);
        if let Some(field) = &problem.field {
            extensions.set("field", shown(field));
        }
        if !problem.fields.is_empty() {
            let names = problem.fields.iter().map(|name| Value::from(shown(name))).collect();
            extensions.set("fields", Value::List(names));
        }
        if !problem.path.is_empty() {
            let part = |part: &Json| match part {
                Json::String(name) => Value::from(shown(name)),
                part => Value::from_json(part.clone()).unwrap_or_default(),
            };
            extensions.set("path", Value::List(problem.path.iter().map(part).collect()));
        }
    })
}
fn first_error(error: ClientError) -> Error {
    let problem = error.problems.into_iter().next();
    error_of(problem.unwrap_or_else(|| Problem::new("internal", "something went wrong")))
}
/// Adds every problem to the errors of the answer, at the path of this field.
fn report(ctx: &Context<'_>, error: ClientError) {
    for problem in error.problems {
        let error = error_of(problem).into_server_error(ctx.item.pos);
        ctx.add_error(ctx.set_error_path(error));
    }
}
fn invalid(code: &'static str, message: &str) -> ClientError {
    ClientError::invalid(Problem::new(code, message))
}

/// A field of an object that is always complete, such as a page or an embedded resource.
pub(crate) fn plain(shown: &str, name: &str, type_: TypeRef) -> Field {
    let (name, of) = (name.to_owned(), type_.clone());
    Field::new(shown, type_, move |ctx| taken(ctx, &name, &of, false))
}
/// A field or relationship of a record, which is only there when it was selected.
pub(crate) fn selected(shown: &str, name: &str, type_: TypeRef) -> Field {
    let (name, of) = (name.to_owned(), type_.clone());
    Field::new(shown, type_, move |ctx| taken(ctx, &name, &of, true))
}
/// Like [`selected`], for a calculation with arguments.
pub(crate) fn calculation(shown: &str, name: &str, known: Known, type_: TypeRef) -> Field {
    let (name, of) = (name.to_owned(), type_.clone());
    Field::new(shown, type_, move |ctx| {
        match Asked::new(ctx.ctx).args(&ctx.ctx.item.node, &known) {
            Ok(args) => taken(ctx, &key_with(&name, &args), &of, true),
            Err(error) => FieldFuture::new(async { Err::<Option<Value>, _>(first_error(error)) }),
        }
    })
}
fn taken<'a>(
    ctx: ResolverContext<'a>,
    key: &str,
    type_: &TypeRef,
    was_selected: bool,
) -> FieldFuture<'a> {
    let value = ctx.parent_value.downcast_ref::<Json>().and_then(|parent| parent.get(key));
    let result = match value {
        // A generic action has returned the record, and `ash-api` can not load more of it.
        None if was_selected => Err(invalid("not_loaded", "is not available here")),
        value => {
            let value = value.unwrap_or(&Json::Null);
            ctx.ctx.data_unchecked::<Defs>().output(type_, Cow::Borrowed(value))
        }
    };
    match result {
        Ok(value) => FieldFuture::Value(value),
        Err(error) if matches!(type_, TypeRef::NonNull(_)) => {
            FieldFuture::new(async { Err::<Option<Value>, _>(first_error(error)) })
        }
        Err(error) => {
            report(ctx.ctx, error);
            FieldFuture::Value(None)
        }
    }
}
/// The name of a calculation in the result. The one from the client could stand for something else
/// elsewhere in the request.
fn key_with(name: &str, args: &JsonMap<String, Json>) -> String {
    if args.is_empty() { name.to_owned() } else { format!("{name}{}", json!(args)) }
}

/// Reads what a request selects.
struct Asked<'a> {
    ctx: &'a Context<'a>,
    defs: &'a Defs,
}
/// All selections of one relationship.
struct Related<'a> {
    name: &'a str,
    type_: &'a str,
    list: List,
    sets: Vec<&'a SelectionSet>,
}
impl<'a> Asked<'a> {
    fn new(ctx: &'a Context<'a>) -> Self {
        Asked { ctx, defs: ctx.data_unchecked() }
    }
    /// The arguments of a field, with the names and values of Ash.
    fn args(
        &self,
        field: &ast::Field,
        known: &Known,
    ) -> Result<JsonMap<String, Json>, ClientError> {
        let mut args = JsonMap::new();
        for (name, value) in &field.arguments {
            let Some(input) = known.get(name.node.as_str()) else { continue };
            let value = value.node.clone();
            let value = value.into_const_with(|name| Ok::<_, Infallible>(self.variable(&name)));
            let value = value.unwrap_or_default();
            if is_missing(&value) {
                continue;
            }
            let value = self.defs.input(&input.type_, value);
            args.insert(input.name.clone(), value.map_err(|error| at(error, &input.name))?);
        }
        Ok(args)
    }
    /// `async-graphql` takes a variable that was not given for `null`. An update would then clear a field
    /// that the client has not mentioned.
    fn variable(&self, name: &str) -> Value {
        let env = self.ctx.query_env;
        let given = env.variables.iter().find(|(given, _)| given.as_str() == name);
        let mut definitions = env.operation.node.variable_definitions.iter();
        given.map(|(_, value)| value.clone()).unwrap_or_else(|| {
            let definition = definitions.find(|definition| definition.node.name.node == name);
            let default = definition.and_then(|definition| definition.node.default_value.as_ref());
            default.map_or_else(missing, |default| default.node.clone())
        })
    }
    /// The fields of some selections, with the ones of their fragments. Objects without a union have
    /// only one type, so the type of a fragment does not matter.
    fn fields(&self, sets: &[&'a SelectionSet]) -> Vec<&'a ast::Field> {
        let mut fields = vec![];
        for selection in sets.iter().flat_map(|set| &set.items) {
            let set = match &selection.node {
                ast::Selection::Field(field) => {
                    fields.push(&field.node);
                    continue;
                }
                ast::Selection::InlineFragment(fragment) => &fragment.node.selection_set.node,
                ast::Selection::FragmentSpread(spread) => {
                    match self.ctx.query_env.fragments.get(&spread.node.fragment_name.node) {
                        Some(fragment) => &fragment.node.selection_set.node,
                        None => continue,
                    }
                }
            };
            fields.extend(self.fields(&[set]));
        }
        fields
    }
    /// The selections below the fields with a name.
    fn below(&self, sets: &[&'a SelectionSet], name: &str) -> Vec<&'a SelectionSet> {
        let fields = self.fields(sets).into_iter().filter(|field| field.name.node == name);
        fields.map(|field| &field.selection_set.node).collect()
    }
    /// What to load for the records of a type. Everything has its name in Ash in the result, so that
    /// aliases can not get in the way of each other.
    fn selection(&self, type_: &str, sets: &[&'a SelectionSet]) -> Result<Selection, ClientError> {
        // Everything else comes as a whole.
        let Some(record) = self.defs.records.get(type_) else { return Ok(Selection::default()) };
        let mut selection: Vec<Selected> = vec![];
        let mut add = |new: Selected| {
            if !selection.iter().any(|old| old.key() == new.key()) {
                selection.push(new);
            }
        };
        let mut related: Vec<Related<'a>> = vec![];
        for field in self.fields(sets) {
            match record.fields.get(field.name.node.as_str()) {
                None => {}
                Some(Source::Plain(name)) => add(Selected::new(name)),
                Some(Source::Calculation(name, known)) => {
                    let args = self.args(field, known)?;
                    let alias = Some(key_with(name, &args));
                    add(Selected { alias, args, ..Selected::new(name) });
                }
                Some(Source::Related(name, type_, known)) => {
                    let list = list_of(&mut self.args(field, known)?)?;
                    let set = &field.selection_set.node;
                    match related.iter_mut().find(|other| other.name == name) {
                        Some(other) if other.list == list => other.sets.push(set),
                        Some(_) => {
                            let message = "is selected twice with different arguments. Select it once, \
                                           or in two fields of the query";
                            let problem = Problem::new("invalid", message).field(name);
                            return Err(ClientError::invalid(problem));
                        }
                        None => related.push(Related { name, type_, list, sets: vec![set] }),
                    }
                }
            }
        }
        for Related { name, type_, list, sets } in related {
            let nested = self.selection(type_, &sets)?;
            add(Selected { list, nested, ..Selected::new(name) });
        }
        // Without anything, there would be all attributes.
        if selection.is_empty() {
            selection.extend(record.key.iter().map(Selected::new));
        }
        Ok(Selection(selection))
    }
}

/// What a field of `Query` or `Mutation` does.
pub(crate) struct Root {
    pub api: Api,
    pub resource: Resource,
    pub action: String,
    pub kind: Kind,
    /// The type of the records or of the result.
    pub type_: TypeRef,
    /// The names of the primary key, when it is needed.
    pub key: Vec<String>,
    pub known: Known,
    /// How many calls a request can make.
    pub max_calls: usize,
}
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Kind {
    /// Reads a page, and can count the records or not.
    Page { can_count: bool },
    /// Reads a record. It is `null` when there is none.
    One,
    /// Creates, updates or destroys a record.
    Change,
    /// Runs a generic action.
    Value,
    /// Runs a generic action without a result, and answers `true`.
    Nothing,
}
pub(crate) fn resolve(root: Arc<Root>, ctx: ResolverContext<'_>) -> FieldFuture<'_> {
    FieldFuture::new(async move {
        let result = root.answer(ctx.ctx).await;
        // Without `null` here, an error would take the answers of the other fields away as well.
        Ok(result.unwrap_or_else(|error| {
            report(ctx.ctx, error);
            None
        }))
    })
}
impl Root {
    async fn answer<'a>(
        &self,
        ctx: &'a Context<'a>,
    ) -> Result<Option<FieldValue<'a>>, ClientError> {
        let asked = Asked::new(ctx);
        let field = &ctx.item.node;
        let set = &field.selection_set.node;
        // Each of them is a call, and they run at the same time.
        let roots = asked.fields(&[&ctx.query_env.operation.node.selection_set.node]);
        if roots.iter().filter(|root| !root.name.node.starts_with("__")).count() > self.max_calls {
            return Err(invalid("too_large", "too many fields are selected at once"));
        }
        let mut args = asked.args(field, &self.known)?;
        let mut call = Call::new(self.resource, self.action.clone());
        call.scope = scope_of(ctx);
        if !self.key.is_empty() {
            let key = self.key.iter().filter_map(|name| args.remove_entry(name));
            call.key = Some(key.collect());
        }
        let mut records = vec![set];
        match self.kind {
            Kind::Page { can_count } => {
                call.list = list_of(&mut args)?;
                let asks_for = |names: &[&str]| {
                    let fields = asked.fields(&[set]);
                    fields.iter().any(|field| names.contains(&field.name.node.as_str()))
                };
                call.list.count = can_count && asks_for(&["count"]);
                if !asks_for(&["records", "more", "after", "before"]) {
                    call.list.limit = Some(1);
                }
                records = asked.below(&[set], "records");
                call.input = args;
            }
            Kind::One => call.input = args,
            Kind::Change | Kind::Value | Kind::Nothing => {
                // The same field twice is one field for GraphQL, but `async-graphql` would run it twice.
                let name = &field.response_key().node;
                if roots.iter().filter(|root| root.response_key().node == *name).count() > 1 {
                    return Err(invalid(
                        "invalid",
                        "is there twice. Put everything into one field",
                    ));
                }
                if let Some(Json::Object(input)) = args.remove("input") {
                    call.input = input;
                }
            }
        }
        call.selection = asked.selection(self.type_.type_name(), &records)?;
        let json = match self.api.call(call).await {
            Ok(Reply::Page(page)) => json!({
                "records": page.records,
                "more": page.more,
                "after": page.after,
                "before": page.before,
                "count": page.count,
            }),
            Ok(reply) => reply.into_json(),
            Err(error) if self.kind == Kind::One && error.status == Status::NotFound => {
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        match self.kind {
            Kind::Page { .. } => Ok(Some(FieldValue::owned_any(json))),
            Kind::Nothing => Ok(Some(FieldValue::value(true))),
            _ => asked.defs.output(&self.type_, Cow::Owned(json)),
        }
    }
}
/// Who asks. It is in the data of the request or connection, where only the server puts something.
fn scope_of(ctx: &Context<'_>) -> RequestScope {
    ctx.data_opt::<RequestScope>().cloned().unwrap_or_default()
}

/// What a field of `Subscription` does.
pub(crate) struct Listen {
    pub api: Api,
    pub resource: Resource,
    pub type_: String,
    pub key: Vec<String>,
    pub known: Known,
}
/// How many subscriptions a connection can still start.
#[derive(Clone)]
pub(crate) struct Room(pub Arc<Semaphore>);

type Events<'a> = Result<FieldValue<'a>, Error>;
impl Listen {
    pub async fn start<'a>(
        self: Arc<Self>,
        ctx: ResolverContext<'a>,
    ) -> Result<impl Stream<Item = Events<'a>> + Send + 'a, Error> {
        let room = match ctx.ctx.data_opt::<Room>() {
            Some(Room(room)) => match room.clone().try_acquire_owned() {
                Ok(room) => Some(room),
                Err(_) => {
                    let text = "there are too many subscriptions on this connection";
                    return Err(error_of(Problem::new("too_many_subscriptions", text)));
                }
            },
            None => None,
        };
        let watching = self.watch(ctx.ctx).map_err(first_error)?;
        // The stream keeps the future of `next` until it is done, however often it is polled.
        let state = (watching, VecDeque::<Event>::new(), room);
        Ok(stream::try_unfold(state, move |(mut watching, mut events, room)| {
            let this = self.clone();
            async move {
                loop {
                    if let Some(event) = events.pop_front() {
                        let event = FieldValue::owned_any(this.event(event));
                        return Ok(Some((event, (watching, events, room))));
                    }
                    events.extend(watching.next().await.map_err(first_error)?);
                }
            }
        }))
    }
    fn watch(&self, ctx: &Context<'_>) -> Result<Watching, ClientError> {
        let asked = Asked::new(ctx);
        let field = &ctx.item.node;
        let mut args = asked.args(field, &self.known)?;
        let records = asked.below(&[&field.selection_set.node], "record");
        let mut watch = Watch::new(self.resource);
        watch.scope = scope_of(ctx);
        watch.selection = asked.selection(&self.type_, &records)?;
        for name in &self.key {
            // The event has it as well.
            if !watch.selection.0.iter().any(|selected| selected.key() == name) {
                watch.selection.0.push(Selected::new(name));
            }
        }
        if let Some(Json::Array(known)) = args.remove("known") {
            let key = |key: Json| match key {
                Json::Object(key) => key,
                key => self.key.iter().map(|name| (name.clone(), key.clone())).collect(),
            };
            watch.known = known.into_iter().map(key).collect();
        }
        watch.filter = list_of(&mut args)?.filter;
        self.api.watch(watch)
    }
    fn event(&self, event: Event) -> Json {
        let of_record = |kind: &str, record: Json| {
            let key: JsonMap<String, Json> =
                self.key.iter().map(|name| (name.clone(), record[name].clone())).collect();
            json!({"kind": kind, "key": key, "record": record})
        };
        match event {
            Event::Created(record) => of_record("created", record),
            Event::Updated(record) => of_record("updated", record),
            Event::Gone(key) => json!({"kind": "gone", "key": key}),
            // Nobody has asked for the records of the beginning, so this is only about changes.
            Event::Missed | Event::Snapshot { .. } => json!({"kind": "missed"}),
        }
    }
}
