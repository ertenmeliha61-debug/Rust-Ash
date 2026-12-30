//! Publishes notifications to a pub sub broker (`Ash.Notifier.PubSub`).
//!
//! A resource with the [`PubSub`] notifier publishes the results of its actions as its `pub_sub`
//! section says. A publication has a topic, made from text and from fields of the record, which are
//! joined with the delimiter. With a prefix of `post`, the topic `["updated", :id]` becomes
//! `post:updated:<id>`.
//!
//! * A list of alternatives publishes to a topic for each of them, in every combination.
//! * `nil` in a list of alternatives leaves the segment out.
//! * `:_tenant` is the tenant and `:_pkey` the primary key, with its fields joined by `-`.
//! * With `previous_values? true`, updates publish to the topics of the old and of the new values.
//! * Nothing is published to a topic that contains a field that is `nil` or not available.

mod dsl;
mod publish;

pub(crate) use dsl::complete;

use super::{Notification, Notifier};
use crate::load::LoadStatement;
use crate::resource::ActionType;
use crate::{Action, Atom, Keyword, Resource, TypeRef, Value};
use std::sync::Arc;

/// Part of a topic: literal text, an attribute, or alternatives.
#[derive(Clone, Debug, PartialEq)]
pub enum TopicPart {
    Text(String),
    /// The value of a field of the record, for old and new values. `:_tenant` and `:_pkey` are
    /// the tenant and the primary key.
    Field(Atom),
    /// Publishes once for each part.
    AnyOf(Vec<TopicPart>),
    /// Leaves the segment out.
    Nil,
}
impl From<&str> for TopicPart {
    fn from(value: &str) -> Self {
        TopicPart::Text(value.into())
    }
}
impl From<Atom> for TopicPart {
    fn from(value: Atom) -> Self {
        TopicPart::Field(value)
    }
}
impl TopicPart {
    /// The fields in a topic, including the ones in alternatives.
    pub(crate) fn fields(parts: &[TopicPart]) -> Vec<Atom> {
        let mut fields = vec![];
        for part in parts {
            match part {
                TopicPart::Field(name) => fields.push(*name),
                TopicPart::AnyOf(parts) => fields.extend(TopicPart::fields(parts)),
                TopicPart::Text(_) | TopicPart::Nil => {}
            }
        }
        fields
    }
}
/// How the broadcast value is made.
#[derive(Clone)]
pub enum PublicationTransform {
    Function(Arc<dyn Fn(&Notification) -> Value + Send + Sync>),
    /// The value of a calculation of the resource.
    Calculation(Atom),
}
/// Matches publications to actions.
#[derive(Clone, Debug, PartialEq)]
pub enum PublishOn {
    /// `publish :action`
    Action(Atom),
    /// `publish_all :type`
    Type(ActionType),
}
/// Decides which notifications are published.
pub type PublicationFilter = Arc<dyn Fn(&Notification) -> bool + Send + Sync>;

/// `publish` or `publish_all`
#[derive(Clone)]
pub struct Publication {
    pub on: PublishOn,
    pub topic: Vec<TopicPart>,
    /// Defaults to the action name.
    pub event: Option<String>,
    pub except: Vec<Atom>,
    pub returns: Option<TypeRef>,
    pub constraints: Keyword,
    pub public: bool,
    pub load: LoadStatement,
    pub filter: Option<PublicationFilter>,
    pub transform: Option<PublicationTransform>,
    pub dispatcher: Option<Atom>,
    pub previous_values: bool,
}
impl Publication {
    pub fn new(on: PublishOn, topic: Vec<TopicPart>) -> Self {
        Publication {
            on,
            topic,
            event: None,
            except: vec![],
            returns: None,
            constraints: Keyword::new(),
            public: false,
            load: LoadStatement::default(),
            filter: None,
            transform: None,
            dispatcher: None,
            previous_values: false,
        }
    }
    /// `publish :action, topic`
    pub fn action(name: impl Into<Atom>, topic: Vec<TopicPart>) -> Self {
        Publication::new(PublishOn::Action(name.into()), topic)
    }
    /// `publish_all :type, topic`
    pub fn all(type_: ActionType, topic: Vec<TopicPart>) -> Self {
        Publication::new(PublishOn::Type(type_), topic)
    }
    /// Applies any change to the publication. Builder style.
    pub fn tap(mut self, f: impl FnOnce(&mut Self)) -> Self {
        f(&mut self);
        self
    }
    /// Whether an action is published.
    pub fn matches(&self, action: &Action) -> bool {
        match self.on {
            PublishOn::Action(name) => name == action.name,
            PublishOn::Type(type_) => type_ == action.type_ && !self.except.contains(&action.name),
        }
    }
}
/// What is broadcast.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BroadcastType {
    /// The notification itself.
    #[default]
    Notification,
    /// `%{topic, event, payload: notification}`
    PhoenixBroadcast,
    /// `%{topic, event, payload}`, as a map.
    Broadcast,
}
/// The payload of a broadcast.
#[derive(Clone, Debug)]
pub enum Payload {
    Notification(Box<Notification>),
    /// The result of a `transform`.
    Value(Value),
    /// A message that says where it was sent, for `broadcast_type` [`BroadcastType::Broadcast`] and
    /// [`BroadcastType::PhoenixBroadcast`].
    Broadcast {
        type_: BroadcastType,
        topic: String,
        event: String,
        payload: Box<Payload>,
    },
}
impl Payload {
    /// The notification, unless it was transformed.
    pub fn notification(&self) -> Option<&Notification> {
        match self {
            Payload::Notification(notification) => Some(notification),
            Payload::Value(_) => None,
            Payload::Broadcast { payload, .. } => payload.notification(),
        }
    }
    /// The transformed value.
    pub fn value(&self) -> Option<&Value> {
        match self {
            Payload::Notification(_) => None,
            Payload::Value(value) => Some(value),
            Payload::Broadcast { payload, .. } => payload.value(),
        }
    }
}
/// Sends messages to subscribers.
pub trait Broker: Send + Sync + 'static {
    /// `dispatcher` is the dispatcher option of the publication.
    fn broadcast(&self, topic: &str, event: &str, payload: Payload, dispatcher: Option<Atom>);
    /// Called in place of [`Broker::broadcast`] when the `name` option is set: `name` says which of
    /// several pub sub servers to use.
    fn broadcast_named(
        &self,
        name: Atom,
        topic: &str,
        event: &str,
        payload: Payload,
        dispatcher: Option<Atom>,
    ) {
        let _ = name;
        self.broadcast(topic, event, payload, dispatcher)
    }
}
/// The `pub_sub` section.
#[derive(Clone)]
pub struct PubSubDsl {
    pub module: &'static dyn Broker,
    pub prefix: Option<String>,
    pub delimiter: String,
    pub broadcast_type: BroadcastType,
    pub name: Option<Atom>,
    pub transform: Option<PublicationTransform>,
    pub filter: Option<PublicationFilter>,
    pub publications: Vec<Publication>,
}
impl PubSubDsl {
    pub fn new(module: &'static dyn Broker) -> Self {
        PubSubDsl {
            module,
            prefix: None,
            delimiter: ":".into(),
            broadcast_type: BroadcastType::Notification,
            name: None,
            transform: None,
            filter: None,
            publications: vec![],
        }
    }
    /// Adds a publication. Builder style.
    pub fn publish(mut self, publication: Publication) -> Self {
        self.publications.push(publication);
        self
    }
    /// Applies any change to the definition. Builder style.
    pub fn tap(mut self, f: impl FnOnce(&mut Self)) -> Self {
        f(&mut self);
        self
    }
}
/// The publications of a resource. The ones that are transformed by a calculation have the type of the
/// calculation as `returns`, unless they give one themselves.
pub fn publications(resource: Resource) -> Vec<Publication> {
    let mut publications = match &resource.def().dsl.pub_sub {
        Some(pub_sub) => pub_sub.publications.clone(),
        None => vec![],
    };
    // Types of `:auto` calculations are not known when the resource is defined.
    for publication in publications.iter_mut().filter(|publication| publication.returns.is_none()) {
        if let Some(PublicationTransform::Calculation(name)) = publication.transform
            && let Some(calculation) = resource.calculation(name)
        {
            publication.returns = Some(calculation.type_.clone());
            publication.constraints = calculation.constraints.clone();
        }
    }
    publications
}
/// The notifier. Add it to `notifiers` of a resource and configure it in the `pub_sub` section.
#[derive(Clone, Copy, Debug)]
pub struct PubSub;
impl Notifier for PubSub {
    fn name(&self) -> Atom {
        crate::atom!("Ash.Notifier.PubSub")
    }
    fn notify(&self, notification: &Notification) {
        publish::notify(notification)
    }
    fn requires_original_data(&self, resource: Resource, action: &Action) -> bool {
        let needs_field = |publication: &Publication| {
            TopicPart::fields(&publication.topic).iter().any(|name| resource.field(*name).is_some())
        };
        publish::publications(resource, action).any(|p| p.previous_values && needs_field(p))
    }
    fn load(&self, resource: Resource, action: &Action) -> LoadStatement {
        publish::load(resource, action)
    }
}
