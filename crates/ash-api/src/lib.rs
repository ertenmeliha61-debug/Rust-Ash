//! What the web interfaces of Ash have in common.
//!
//! `ash-rest`, `ash-graphql`, `ash-mcp` and `ash-realtime` only differ in how requests and answers look.
//! What a client can call, what it gets to see, and what an error tells it, is decided here, so that it
//! is the same for all of them.
//!
//! A resource says which of its actions clients can call:
//!
//! ```
//! use ash::data_layer::ets::Ets;
//! use ash::http::RequestScope;
//! use ash::prelude::*;
//! use ash_api::{Api, Call, Expose, Reply};
//!
//! resource! {
//!     pub Ticket, domain: Support, data_layer: Ets, extensions: [Expose];
//!     api { actions [:read, :open]  name "tickets" }
//!     attributes {
//!         uuid_primary_key :id
//!         attribute :subject, :string, public?: true, allow_nil?: false
//!         attribute :note, :string, default: "only for us"
//!     }
//!     actions { defaults [:read]  create :open { accept [:subject] } }
//! }
//! domain! { pub Support; resources { resource Ticket } }
//!
//! # #[tokio::main]
//! # async fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let api = Api::of([Support::domain()])?;
//! let mut call = Call::new(Ticket, "open");
//! call.input.insert("subject".into(), "Printer".into());
//! // Who asks: what a middleware has found out about the request.
//! call.scope = RequestScope { actor: Some(map! { name: "Ada" }.into()), ..Default::default() };
//! let Reply::Record(ticket) = api.call(call).await? else { unreachable!() };
//! assert_eq!(ticket["subject"], "Printer");
//! assert!(ticket.get("note").is_none());
//! # Ok(())
//! # }
//! ```
//!
//! * [`Api`] knows the actions, and [calls](Api::call) them in a thread for blocking code.
//! * [`Selection`] says which fields a client wants. Only public ones can be selected, shown, filtered
//!   and sorted by, and only relationships to resources that are exposed with a read action.
//! * [`ClientError`] is what clients get to know of an error.
//! * [`schema`] describes inputs and results as JSON Schema.
//! * [`changes`] tells what was created, updated and destroyed, and [`Api::watch`] what one client may know
//!   of that.
//! * [`Interface`] tells which actions an interface serves, and where.

mod call;
mod error;
mod feed;
mod interface;
pub mod schema;
mod select;
mod watch;

pub use call::{Call, List, Page, Reply};
pub use error::{ClientError, Problem, Status};
pub use feed::{Change, Changes, Feed, Relay, changes, missed, receive, set_relay};
pub use interface::{Entry, Interface, Protocol};
pub use select::{Selected, Selection};
pub use watch::{Event, Watch, Watching};

use ash::manifest::{self, ActionEntrypoint, Manifest, ManifestOpts, TypeKind};
use ash::notifier::Notifier;
use ash::resource::verifiers::Verifier;
use ash::resource::{ActionType, Extension, SectionSpec};
use ash::types::{ConstraintKind, ConstraintSpec};
use ash::{AshError, Atom, Domain, Map, Resource, Result, Value, atom};
use serde_json::{Map as JsonMap, Value as Json};
use std::collections::HashMap;
use std::sync::Arc;

/// The extension for resources that clients can use. Its section `api` has these options:
///
/// * `actions`: the actions that clients can call. Required. They have to be public.
/// * `name`: what clients call the resource. Defaults to the `plural_name` of the resource, and then to
///   its `short_name`.
///
/// It also makes [`changes`] tell about the resource.
#[derive(Clone, Copy, Debug)]
pub struct Expose;
impl Extension for Expose {
    fn name(&self) -> Atom {
        atom!("Ash.Api.Expose")
    }
    fn section_specs(&self) -> Vec<SectionSpec> {
        let atoms = ConstraintKind::ListOf(Box::new(ConstraintKind::Atom));
        let name = ConstraintKind::Or(vec![ConstraintKind::String, ConstraintKind::Atom]);
        vec![
            SectionSpec::new("api")
                .option(
                    ConstraintSpec::new("actions", atoms, "The actions that clients can call")
                        .required(),
                )
                .option(ConstraintSpec::new("name", name, "What clients call the resource")),
        ]
    }
    fn verifiers(&self) -> Vec<&'static dyn Verifier> {
        vec![&ActionsExist]
    }
    fn notifier(&self) -> Option<&'static dyn Notifier> {
        Some(&Feed)
    }
}
struct ActionsExist;
impl Verifier for ActionsExist {
    fn verify(&self, resource: Resource) -> Result<()> {
        for name in exposed_actions(resource) {
            let problem = match resource.action(name) {
                None => "there is no such action",
                Some(action) if !action.public => "the action is not public",
                Some(_) => continue,
            };
            return Err(resource.error(&["api", "actions"], format!("`{name}`: {problem}")));
        }
        Ok(())
    }
}
fn exposed_actions(resource: Resource) -> Vec<Atom> {
    let actions = resource.section_option("api", "actions").and_then(Value::as_list);
    actions.unwrap_or_default().iter().filter_map(Value::as_atom).collect()
}

/// What clients must not go beyond.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// How many records a page has when nothing is said. 50 by default.
    pub default_page_size: usize,
    /// The most records of a page, and of a relationship of one record. 250 by default. An action with a
    /// `max_page_size` of its own can have less.
    pub max_page_size: usize,
    /// How deep selected relationships and filters can nest. 8 by default.
    pub max_depth: usize,
    /// How many fields can be selected, with all that are nested. 200 by default.
    pub max_fields: usize,
    /// The `timeout` of each action in milliseconds. 30 seconds by default.
    pub timeout: Option<u64>,
}
impl Default for Limits {
    fn default() -> Self {
        Limits {
            default_page_size: 50,
            max_page_size: 250,
            max_depth: 8,
            max_fields: 200,
            timeout: Some(30_000),
        }
    }
}

/// The resources and actions that clients can use. Cheap to clone.
#[derive(Clone)]
pub struct Api(pub(crate) Arc<Inner>);
#[derive(Clone)]
pub(crate) struct Inner {
    pub manifest: Manifest,
    pub resources: Vec<Exposed>,
    pub by_resource: HashMap<Resource, usize>,
    pub limits: Limits,
}
/// A resource that clients can use.
#[derive(Clone, Debug)]
pub struct Exposed {
    /// What clients call it.
    pub name: String,
    pub resource: Resource,
    /// Its public fields and relationships. Also has relationships to resources that are not exposed, see
    /// [`Api::relationships`].
    pub shape: manifest::Resource,
    /// The actions that clients can call.
    pub actions: Vec<manifest::Action>,
}
impl Exposed {
    /// The action with a name, which can come from a client.
    pub fn action(&self, name: &str) -> Option<&manifest::Action> {
        self.actions.iter().find(|action| action.name.as_str() == name)
    }
    /// Whether an action can not work without a file. JSON has none, so interfaces that only have JSON do not
    /// offer it. `ash-files` does.
    pub fn needs_file(&self, action: &manifest::Action) -> bool {
        let own = self.resource.action(action.name);
        own.into_iter().flat_map(|own| &own.arguments).any(|argument| {
            let type_ = argument.type_.array_inner().unwrap_or(&argument.type_);
            type_.is("file") && !argument.allow_nil
        })
    }
    /// The primary action of a type, if clients can call it.
    pub fn primary(&self, type_: ActionType) -> Option<&manifest::Action> {
        self.actions.iter().find(|action| action.type_ == type_ && action.primary)
    }
    /// The field with a name, which can come from a client.
    pub fn field(&self, name: &str) -> Option<&manifest::Field> {
        self.shape.field(Atom::existing(name)?)
    }
    /// Whether clients can read the resource.
    pub fn is_readable(&self) -> bool {
        self.actions.iter().any(|action| action.type_ == ActionType::Read)
    }
    /// The key of a record from a text in a URL: the value of the primary key, or its values separated by
    /// commas.
    pub fn key_from_text(&self, text: &str) -> Option<JsonMap<String, Json>> {
        let names = &self.shape.primary_key;
        let values: Vec<&str> = match names.len() {
            1 => vec![text],
            _ => text.split(',').collect(),
        };
        let pairs = names.iter().zip(&values);
        (values.len() == names.len())
            .then(|| pairs.map(|(name, value)| (name.to_string(), (*value).into())).collect())
    }
    /// The text for [`key_from_text`](Self::key_from_text), from a record that was shown to a client.
    pub fn key_to_text(&self, record: &Json) -> Option<String> {
        let text = |name: &Atom| match record.get(name.as_str())? {
            Json::String(text) => Some(text.clone()),
            Json::Null => None,
            value => Some(value.to_string()),
        };
        let values: Option<Vec<String>> = self.shape.primary_key.iter().map(text).collect();
        values.map(|values| values.join(","))
    }
}

impl Api {
    /// The resources of some domains that have the extension [`Expose`].
    pub fn of(domains: impl IntoIterator<Item = Domain>) -> Result<Api> {
        let resources = domains.into_iter().flat_map(|domain| domain.resources().iter().copied());
        let exposed = resources.filter(|resource| resource.section("api").is_some());
        Api::new(exposed.flat_map(|resource| {
            exposed_actions(resource).into_iter().map(move |action| (resource, action))
        }))
    }
    /// Any public actions, also of resources without the extension.
    pub fn new<E: Into<ActionEntrypoint>>(actions: impl IntoIterator<Item = E>) -> Result<Api> {
        let entrypoints: Vec<ActionEntrypoint> = actions.into_iter().map(Into::into).collect();
        for ActionEntrypoint { resource, action, .. } in &entrypoints {
            if resource.action(*action).is_none_or(|action| !action.public) {
                let message = format!("{resource:?} has no public action `{action}` to expose");
                return Err(AshError::framework(message));
            }
        }
        let manifest = Manifest::generate(&ManifestOpts::new().action_entrypoints(entrypoints));
        let mut resources: Vec<Exposed> = vec![];
        for shape in &manifest.resources {
            let of_resource = manifest.entrypoints.iter().filter(|e| e.resource == shape.module);
            let actions: Vec<_> = of_resource.map(|entrypoint| entrypoint.action.clone()).collect();
            if actions.is_empty() {
                continue;
            }
            let resource = shape.module;
            let name = resource.section_option("api", "name").and_then(Value::as_text);
            let name = name.map(str::to_owned).unwrap_or_else(|| {
                resource.plural_name().unwrap_or_else(|| resource.short_name()).to_string()
            });
            if let Some(other) = resources.iter().find(|other| other.name == name) {
                let message = format!(
                    "{resource:?} and {:?} are both exposed as `{name}`. Give one of them another \
                     `name` in its section `api`",
                    other.resource
                );
                return Err(AshError::framework(message));
            }
            resources.push(Exposed { name, resource, shape: shape.clone(), actions });
        }
        let positions = resources.iter().enumerate();
        let by_resource = positions.map(|(index, exposed)| (exposed.resource, index)).collect();
        Ok(Api(Arc::new(Inner { manifest, resources, by_resource, limits: Limits::default() })))
    }
    pub fn with_limits(mut self, limits: Limits) -> Api {
        Arc::make_mut(&mut self.0).limits = limits;
        self
    }
    pub fn limits(&self) -> &Limits {
        &self.0.limits
    }
    pub fn manifest(&self) -> &Manifest {
        &self.0.manifest
    }
    /// The resources that clients can use, sorted by the names of their modules.
    pub fn resources(&self) -> &[Exposed] {
        &self.0.resources
    }
    /// The resource with a name, which can come from a client.
    pub fn resource(&self, name: &str) -> Option<&Exposed> {
        self.0.resources.iter().find(|exposed| exposed.name == name)
    }
    pub fn of_resource(&self, resource: Resource) -> Option<&Exposed> {
        self.0.by_resource.get(&resource).map(|index| &self.0.resources[*index])
    }
    /// The relationships that clients can follow, with the resources that they lead to: those that are
    /// exposed with a read action.
    pub fn relationships<'a>(
        &'a self,
        exposed: &'a Exposed,
    ) -> impl Iterator<Item = (&'a manifest::Relationship, &'a Exposed)> {
        exposed.shape.all_relationships().filter_map(|relationship| {
            let destination = self.of_resource(relationship.destination)?;
            destination.is_readable().then_some((relationship, destination))
        })
    }
    pub(crate) fn related(&self, exposed: &Exposed, name: Atom) -> Option<&Exposed> {
        let destination = exposed.shape.relationship(name)?.destination;
        self.of_resource(destination).filter(|destination| destination.is_readable())
    }

    /// The input of an action or calculation. Unions can be given like they are shown, as
    /// `{"type", "value"}`.
    pub(crate) fn input(&self, inputs: &[manifest::Argument], given: JsonMap<String, Json>) -> Map {
        let entries = given.into_iter().map(|(name, value)| {
            let input = inputs.iter().find(|input| input.name.as_str() == name);
            let value = match input {
                Some(input) => self.input_value(&input.type_, value),
                None => value,
            };
            (Value::from(name), Value::from(value))
        });
        entries.collect()
    }
    fn input_value(&self, type_: &manifest::Type, value: Json) -> Json {
        match (type_.kind, value) {
            (_, Json::Null) => Json::Null,
            (TypeKind::TypeRef, value) => {
                let module = type_.module.as_ref();
                let definition = module.and_then(|m| self.definition(m));
                match definition.filter(|definition| definition.kind != TypeKind::TypeRef) {
                    Some(definition) => self.input_value(definition, value),
                    None => value,
                }
            }
            (TypeKind::Array, Json::Array(items)) => match &type_.item_type {
                Some(item) => {
                    items.into_iter().map(|value| self.input_value(item, value)).collect()
                }
                None => Json::Array(items),
            },
            (TypeKind::EmbeddedResource, Json::Object(mut fields)) => {
                let definition = type_.resource_module.and_then(|r| self.embedded(r));
                for field in definition.iter().flat_map(|shape| shape.all_fields()) {
                    if let Some(value) = fields.get_mut(field.name.as_str()) {
                        *value = self.input_value(&field.type_, value.take());
                    }
                }
                Json::Object(fields)
            }
            (TypeKind::Union, Json::Object(mut fields)) => {
                let name = fields.get("type").and_then(Json::as_str);
                let members = type_.members.as_deref().unwrap_or_default();
                let member = members.iter().find(|member| Some(member.name.as_str()) == name);
                match member.filter(|_| fields.len() == 2 && fields.contains_key("value")) {
                    Some(member) => {
                        let value = fields.remove("value").unwrap_or_default();
                        let mut tagged = JsonMap::new();
                        tagged.insert("_union_type".into(), member.name.as_str().into());
                        tagged
                            .insert("_union_value".into(), self.input_value(&member.type_, value));
                        Json::Object(tagged)
                    }
                    None => Json::Object(fields),
                }
            }
            (_, Json::Object(mut fields)) if type_.has_fields() => {
                for field in type_.nested_fields() {
                    if let Some(value) = fields.get_mut(field.name.as_str()) {
                        *value = self.input_value(&field.type_, value.take());
                    }
                }
                Json::Object(fields)
            }
            (_, value) => value,
        }
    }
    pub(crate) fn definition(&self, module: &ash::TypeRef) -> Option<&manifest::Type> {
        self.0.manifest.types.iter().find(|type_| type_.module.as_ref() == Some(module))
    }
    /// The shape of an embedded resource.
    pub(crate) fn embedded(&self, resource: Resource) -> Option<&manifest::Resource> {
        let mut shapes = self.0.manifest.types.iter().filter_map(|type_| type_.resource.as_deref());
        shapes.find(|shape| shape.module == resource)
    }
}
