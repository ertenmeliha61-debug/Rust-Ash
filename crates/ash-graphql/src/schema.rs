//! The fields of `Query`, `Mutation` and `Subscription`.

use crate::Options;
use crate::build::{Builder, Way, called, described, nn};
use crate::defs::{Inputs, Known};
use crate::names::{Taken, camel, pascal};
use crate::resolve::{Kind, Listen, Root, resolve};
use ash::manifest::Action;
use ash::resource::ActionType;
use ash::{AshError, Result};
use ash_api::{Api, Entry, Exposed, Protocol};
use async_graphql::dynamic::{
    Field, Object, Schema, Subscription, SubscriptionField, SubscriptionFieldFuture, TypeRef,
};
use std::sync::Arc;

/// The schema, and the actions that its fields call.
pub(crate) fn schema(api: &Api, options: &Options) -> Result<(Schema, Vec<Entry>)> {
    let mut roots = Roots {
        builder: Builder::new(api)?,
        query: Object::new("Query"),
        queries: Taken::default(),
        mutation: Object::new("Mutation"),
        mutations: Taken::default(),
        subscription: Subscription::new("Subscription"),
        subscriptions: Taken::default(),
        max_calls: options.max_calls,
        entries: vec![],
    };
    let (mut has_query, mut has_mutation, mut has_subscription) = (false, false, false);
    for exposed in api.resources() {
        for action in exposed.actions.iter().filter(|action| !exposed.needs_file(action)) {
            if action.type_ == ActionType::Read {
                has_query = true;
                roots.read(exposed, action)?;
            } else {
                has_mutation = true;
                roots.mutate(exposed, action)?;
            }
        }
        if let Some(action) = exposed.primary(ActionType::Read).filter(|_| options.subscriptions) {
            has_subscription = true;
            roots.subscribe(exposed, action)?;
        }
    }
    if !has_query {
        let message = "GraphQL needs at least one query. Expose a read action";
        return Err(AshError::framework(message));
    }
    let mutation = has_mutation.then_some("Mutation");
    let subscription = has_subscription.then_some("Subscription");
    let mut schema = Schema::build("Query", mutation, subscription)
        .limit_depth(options.max_depth)
        .limit_complexity(options.max_complexity)
        .limit_directives(16)
        .data(roots.builder.defs)
        .register(roots.query);
    if has_mutation {
        schema = schema.register(roots.mutation);
    }
    if has_subscription {
        schema = schema.register(roots.subscription);
    }
    for type_ in roots.builder.types {
        schema = schema.register(type_);
    }
    if !options.introspection {
        // Suggestions tell the names of the schema as well.
        schema = schema.disable_introspection().disable_suggestions();
    }
    let schema = schema.finish();
    let schema =
        schema.map_err(|error| AshError::framework(format!("the GraphQL schema: {error}")))?;
    Ok((schema, roots.entries))
}

struct Roots<'a> {
    builder: Builder<'a>,
    query: Object,
    queries: Taken,
    mutation: Object,
    mutations: Taken,
    subscription: Subscription,
    subscriptions: Taken,
    max_calls: usize,
    entries: Vec<Entry>,
}
/// Builders are changed by value.
fn change<T>(slot: &mut T, empty: T, change: impl FnOnce(T) -> T) {
    *slot = change(std::mem::replace(slot, empty));
}
fn describe(exposed: &Exposed, action: &Action) -> String {
    format!("the action `{}` of {}", action.name, called(exposed))
}

impl<'a> Roots<'a> {
    fn root(&self, exposed: &Exposed, action: &Action, kind: Kind, type_: &TypeRef) -> Root {
        Root {
            api: self.builder.api.clone(),
            resource: exposed.resource,
            action: action.name.to_string(),
            kind,
            type_: type_.clone(),
            key: vec![],
            known: Known::new(),
            max_calls: self.max_calls,
        }
    }
    fn enter(&mut self, method: &str, name: &str, exposed: &Exposed, action: &Action) {
        self.entries.push(Entry {
            protocol: Protocol::GraphQl,
            method: method.to_owned(),
            target: name.to_owned(),
            resource: exposed.resource,
            action: action.name,
        });
    }
    /// The names of the primary key in Ash.
    fn key_names(exposed: &Exposed) -> Vec<String> {
        exposed.shape.primary_key.iter().map(ToString::to_string).collect()
    }
    fn read(&mut self, exposed: &'a Exposed, action: &'a Action) -> Result<()> {
        let what = describe(exposed, action);
        let one = exposed.resource.short_name();
        let prefix = pascal(&format!("{}_{}", self.builder.record_name(exposed), action.name));
        let name = match (action.primary, action.get) {
            (true, false) => exposed.name.clone(),
            (true, true) => one.to_string(),
            (false, false) => format!("{}_{}", exposed.name, action.name),
            (false, true) => format!("{one}_{}", action.name),
        };
        if !action.get {
            self.page(exposed, action, &camel(&name), &prefix, &what)?;
        }
        if action.primary && !action.get && camel(&exposed.name) == camel(one.as_str()) {
            let message = format!(
                "{} is called `{one}`, whether it is one or many. Say `name \"..\"` in its section \
                 `api`, or give it a `plural_name`",
                called(exposed)
            );
            return Err(AshError::framework(message));
        }
        if action.primary || action.get {
            let record = TypeRef::named(self.builder.record(exposed)?);
            let mut root = self.root(exposed, action, Kind::One, &record);
            let mut inputs = Inputs::default();
            let name = if action.get { camel(&name) } else { camel(one.as_str()) };
            if !action.get {
                // Without a public key there is no way to ask for one record.
                let Some(key) = self.builder.key(exposed)? else { return Ok(()) };
                inputs = key;
                root.key = Self::key_names(exposed);
            }
            self.builder.arguments(&mut inputs, &action.inputs, &prefix, &what)?;
            root.known = inputs.known;
            let field = root_field(&name, record, root);
            let field = inputs.values.into_iter().fold(field, Field::argument);
            let field = described!(field, action.description.as_deref());
            self.queries.take(&name, format!("one record with {what}"))?;
            self.enter("query", &name, exposed, action);
            change(&mut self.query, Object::new("Query"), |query| query.field(field));
        }
        Ok(())
    }
    fn page(
        &mut self,
        exposed: &'a Exposed,
        action: &'a Action,
        name: &str,
        prefix: &str,
        what: &str,
    ) -> Result<()> {
        let page = TypeRef::named(self.builder.page(exposed)?);
        let pagination = action.pagination.as_ref();
        let can_count = pagination.is_some_and(|pagination| pagination.countable);
        let record = TypeRef::named(self.builder.record_name(exposed));
        let mut root = self.root(exposed, action, Kind::Page { can_count }, &record);
        let mut inputs = Inputs::default();
        self.builder.narrowing(&mut inputs, exposed, what)?;
        let mut paging = vec!["limit"];
        if pagination.is_none_or(|pagination| pagination.offset) {
            paging.push("offset");
        }
        if pagination.is_some_and(|pagination| pagination.keyset) {
            paging.extend(["after", "before"]);
        }
        self.builder.paging(&mut inputs, &paging, what)?;
        self.builder.arguments(&mut inputs, &action.inputs, prefix, what)?;
        root.known = inputs.known;
        let field = root_field(name, page, root);
        let field = inputs.values.into_iter().fold(field, Field::argument);
        let field = described!(field, action.description.as_deref());
        self.queries.take(name, what)?;
        self.enter("query", name, exposed, action);
        change(&mut self.query, Object::new("Query"), |query| query.field(field));
        Ok(())
    }
    fn mutate(&mut self, exposed: &'a Exposed, action: &'a Action) -> Result<()> {
        let what = describe(exposed, action);
        let (own, one) = (action.name.as_str(), exposed.resource.short_name());
        // `open_ticket` does not need the name of the resource again.
        let has_name = own == one.as_str() || own.ends_with(&format!("_{one}"));
        let name = if has_name { own.to_owned() } else { format!("{own}_{one}") };
        let (name, type_name) = (camel(&name), pascal(&name));

        let (kind, type_) = match action.type_ {
            ActionType::Destroy => {
                let key = self.builder.key_object(exposed)?;
                (Kind::Change, TypeRef::named(key.unwrap_or_default()))
            }
            ActionType::Action => {
                let (result, of) = (format!("{type_name}Result"), format!("the result of {what}"));
                match &action.returns {
                    Some(returns) => {
                        let type_ = self.builder.type_of(returns, &result, &of, Way::Out)?;
                        (Kind::Value, type_)
                    }
                    None => (Kind::Nothing, TypeRef::named(TypeRef::BOOLEAN)),
                }
            }
            _ => (Kind::Change, TypeRef::named(self.builder.record(exposed)?)),
        };
        let mut root = self.root(exposed, action, kind, &type_);
        let mut inputs = Inputs::default();
        if matches!(action.type_, ActionType::Update | ActionType::Destroy) {
            let Some(key) = self.builder.key(exposed)? else {
                let message = format!(
                    "{what} needs a record, but its primary key is not public. Make it public, or do \
                     not expose the action"
                );
                return Err(AshError::framework(message));
            };
            inputs = key;
            root.key = Self::key_names(exposed);
        }
        if let Some(input) = self.builder.action_input(exposed, action, &type_name, &what)? {
            inputs.add("input", "input", input, None, format!("the inputs of {what}"))?;
        }
        root.known = inputs.known;
        let field = root_field(&name, type_, root);
        let field = inputs.values.into_iter().fold(field, Field::argument);
        let field = described!(field, action.description.as_deref());
        self.mutations.take(&name, what)?;
        self.enter("mutation", &name, exposed, action);
        change(&mut self.mutation, Object::new("Mutation"), |mutation| mutation.field(field));
        Ok(())
    }
    fn subscribe(&mut self, exposed: &'a Exposed, action: &Action) -> Result<()> {
        let what = format!("the subscription for {}", called(exposed));
        let name = camel(&format!("{}_changed", exposed.resource.short_name()));
        let change_type = self.builder.change(exposed)?;
        let mut inputs = Inputs::default();
        let filter = TypeRef::named(self.builder.filter(exposed)?);
        let description = Some("Only records that match.");
        inputs.add("filter", "filter", filter, description, "the filter".into())?;
        let key = self.builder.key_input(exposed)?;
        let key_names = if key.is_some() { Self::key_names(exposed) } else { vec![] };
        if let Some(key) = key {
            let type_ = TypeRef::List(Box::new(nn(key)));
            let description = Some(
                "The records that you have already, to hear when they are gone. Without it, you only \
                 hear that of records that the subscription has told you about.",
            );
            inputs.add("known", "known", type_, description, "the known records".into())?;
        }
        let listen = Arc::new(Listen {
            api: self.builder.api.clone(),
            resource: exposed.resource,
            type_: self.builder.record_name(exposed),
            key: key_names,
            known: inputs.known,
        });
        let field = SubscriptionField::new(&name, TypeRef::named_nn(change_type), move |ctx| {
            SubscriptionFieldFuture::new(listen.clone().start(ctx))
        });
        let field = inputs.values.into_iter().fold(field, SubscriptionField::argument);
        self.subscriptions.take(&name, what)?;
        self.enter("subscription", &name, exposed, action);
        change(&mut self.subscription, Subscription::new("Subscription"), |subscription| {
            subscription.field(field)
        });
        Ok(())
    }
}
fn root_field(name: &str, type_: TypeRef, root: Root) -> Field {
    let root = Arc::new(root);
    Field::new(name, type_, move |ctx| resolve(root.clone(), ctx))
}
