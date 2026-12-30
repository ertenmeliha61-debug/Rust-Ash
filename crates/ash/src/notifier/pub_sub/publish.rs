//! Filling in topics and broadcasting.

use super::*;
use crate::config::{LogLevel, log};
use crate::load::LoadItem;
use crate::notifier::NotifierDependencies;
use crate::notifier::dependencies::place_values;
use crate::query::QueryCalculation;
use crate::{Record, Resource, atom};
use std::borrow::Cow;

fn section(resource: Resource) -> Option<&'static PubSubDsl> {
    resource.def().dsl.pub_sub.as_ref()
}
/// The publications of an action.
pub(super) fn publications<'a>(
    resource: Resource,
    action: &'a Action,
) -> impl Iterator<Item = &'static Publication> + use<'a> {
    let all = section(resource).map(|s| s.publications.as_slice()).unwrap_or_default();
    all.iter().filter(|publication| publication.matches(action))
}

/// The key that the values a publication needs are loaded under.
fn dependency_key(index: usize) -> Value {
    Value::tuple([Value::atom("pub_sub_dependency"), Value::from(index)])
}

/// Everything the publications of an action need. Each one has its own calculation, so that it only
/// sees what it asked for.
pub(super) fn load(resource: Resource, action: &Action) -> LoadStatement {
    let mut statement = LoadStatement::new();
    for (index, publication) in publications(resource, action).enumerate() {
        if let Some(PublicationTransform::Calculation(name)) = publication.transform
            && let Some(calculation) = resource.calculation(name)
            && let Ok(calculation) = QueryCalculation::new(
                name,
                calculation.calculation.clone(),
                Some(calculation.type_.clone()),
                calculation.constraints.clone(),
            )
        {
            statement.push(calculation);
        }
        let needed = publication_statement(publication, resource, action);
        if !needed.is_empty() {
            let module = Arc::new(NotifierDependencies { statement: needed, notifier: None });
            if let Ok(calculation) = QueryCalculation::new(
                dependency_key(index),
                module,
                Some("map".into()),
                Keyword::new(),
            ) {
                statement.push(calculation);
            }
        }
    }
    statement
}

/// What a publication loads: its `load` option, and the fields in its topic that the action does
/// not select.
fn publication_statement(
    publication: &Publication,
    resource: Resource,
    action: &Action,
) -> LoadStatement {
    let mut statement = LoadStatement::new();
    let add = |statement: &mut LoadStatement, item: LoadItem| {
        if !statement.0.contains(&item) {
            statement.push(item);
        }
    };
    publication.load.iter().cloned().for_each(|item| add(&mut statement, item));
    let fields = TopicPart::fields(&publication.topic);
    if fields.is_empty() {
        return statement;
    }
    let selected = match &action.action_select {
        Some(select) => select.clone(),
        None => resource.selected_by_default_attribute_names(),
    };
    for name in fields {
        let needs_load = if resource.attribute(name).is_some() {
            !selected.contains(&name)
        } else {
            resource.calculation(name).is_some() || resource.aggregate(name).is_some()
        };
        if needs_load {
            add(&mut statement, name.into());
        }
    }
    statement
}

pub(super) fn notify(notification: &Notification) {
    let (Some(resource), Some(action)) = (notification.resource, &notification.action) else {
        return;
    };
    let Some(section) = section(resource) else {
        return;
    };
    for (index, publication) in publications(resource, action).enumerate() {
        let statement = publication_statement(publication, resource, action);
        // Filters can use what is loaded.
        let notification = enrich(notification, index, &statement);
        let accepts = |filter: &Option<PublicationFilter>| {
            filter.as_ref().is_none_or(|filter| filter(&notification))
        };
        if accepts(&publication.filter) && accepts(&section.filter) {
            publish(section, publication, &notification);
        }
    }
}
/// Puts what was loaded for a publication on the data of the notification.
fn enrich<'a>(
    notification: &'a Notification,
    index: usize,
    statement: &LoadStatement,
) -> Cow<'a, Notification> {
    let mut notification = Cow::Borrowed(notification);
    if !statement.is_empty()
        && let Some(record) = &notification.data
        && let Some(Value::Map(values)) = record.calculations.get(&dependency_key(index)).cloned()
        && let Some(record) = &mut notification.to_mut().data
    {
        place_values(record, &values, statement);
    }
    notification
}

fn publish(section: &PubSubDsl, publication: &Publication, notification: &Notification) {
    let action = notification.action_name().map(|name| name.to_string());
    let event = publication.event.clone().or(action).unwrap_or_default();
    let topics = topics(section, publication, notification);
    if crate::config::get().pub_sub_debug {
        log(
            LogLevel::Debug,
            &format!("Broadcasting to topics {topics:?}\n\nNotification:\n\n{notification:?}"),
        );
    }
    let value = match publication.transform.as_ref().or(section.transform.as_ref()) {
        Some(PublicationTransform::Function(transform)) => Payload::Value(transform(notification)),
        Some(PublicationTransform::Calculation(name)) => {
            let data = notification.data.as_ref();
            let value = data.and_then(|data| data.calculations.get_atom(*name)).cloned();
            Payload::Value(value.unwrap_or(Value::Nil))
        }
        None => Payload::Notification(Box::new(notification.clone())),
    };
    for topic in topics {
        let payload = match section.broadcast_type {
            BroadcastType::Notification => value.clone(),
            type_ => Payload::Broadcast {
                type_,
                topic: topic.clone(),
                event: event.clone(),
                payload: Box::new(value.clone()),
            },
        };
        match section.name {
            Some(name) => section.module.broadcast_named(
                name,
                &topic,
                &event,
                payload,
                publication.dispatcher,
            ),
            None => section.module.broadcast(&topic, &event, payload, publication.dispatcher),
        }
    }
}

/// The topics to publish to, with the prefix.
fn topics(
    section: &PubSubDsl,
    publication: &Publication,
    notification: &Notification,
) -> Vec<String> {
    let prefix = section.prefix.as_deref().unwrap_or_default();
    let mut topics: Vec<String> = vec![];
    let source = TopicSource { notification, previous_values: publication.previous_values };
    for segments in source.combinations(&publication.topic) {
        let topic = segments.join(&section.delimiter);
        let topic = match (prefix, topic.as_str()) {
            ("", _) => topic,
            (_, "") => prefix.to_owned(),
            _ => format!("{prefix}{}{topic}", section.delimiter),
        };
        if !topics.contains(&topic) {
            topics.push(topic);
        }
    }
    topics
}

/// Where the values in topics come from.
struct TopicSource<'a> {
    notification: &'a Notification,
    previous_values: bool,
}
impl TopicSource<'_> {
    /// Every combination of the alternatives of each part, as lists of segments.
    fn combinations(&self, parts: &[TopicPart]) -> Vec<Vec<String>> {
        parts.iter().fold(vec![vec![]], |topics, part| {
            let alternatives = self.segments(part);
            let extend = |topic: Vec<String>| {
                let with = |segments: &Vec<String>| {
                    topic.iter().chain(segments).cloned().collect::<Vec<_>>()
                };
                alternatives.iter().map(with).collect::<Vec<_>>()
            };
            topics.into_iter().flat_map(extend).collect()
        })
    }
    /// What a part of a topic can stand for: any number of segments, since lists have one for each
    /// item. No alternatives at all mean that there is nothing to publish.
    fn segments(&self, part: &TopicPart) -> Vec<Vec<String>> {
        match part {
            TopicPart::Nil => vec![vec![]],
            TopicPart::Text(text) => vec![vec![text.clone()]],
            TopicPart::AnyOf(parts) => parts.iter().flat_map(|part| self.segments(part)).collect(),
            TopicPart::Field(name) if *name == atom!("_tenant") => {
                let changeset = self.notification.changeset.as_deref();
                let tenant = changeset.and_then(|c| c.to_tenant.as_ref());
                tenant.map(texts).into_iter().collect()
            }
            TopicPart::Field(name) => {
                let mut found: Vec<Vec<String>> = vec![];
                for record in self.previous_data().into_iter().chain(&self.notification.data) {
                    let segments = if *name == atom!("_pkey") {
                        vec![primary_key(record)]
                    } else {
                        let value = topic_value(record, *name);
                        if !is_publishable(&value, record.resource) {
                            continue;
                        }
                        texts(&value)
                    };
                    if !found.contains(&segments) {
                        found.push(segments);
                    }
                }
                found
            }
        }
    }
    /// The record before the action, when its values matter.
    fn previous_data(&self) -> Option<&Record> {
        let action = self.notification.action.as_ref()?;
        let is_change = matches!(action.type_, ActionType::Update | ActionType::Destroy);
        if !self.previous_values || !is_change {
            return None;
        }
        self.notification.changeset.as_ref()?.data_record()
    }
}
/// A value as text, or the items of a list.
fn texts(value: &Value) -> Vec<String> {
    match value {
        Value::List(items) => items.iter().flat_map(texts).collect(),
        _ => vec![value.to_string()],
    }
}
fn primary_key(record: &Record) -> String {
    let values = record.resource.primary_key().iter().map(|name| record.value(*name).to_string());
    values.collect::<Vec<_>>().join("-")
}
/// The value of a field, which may have been loaded into `calculations`.
fn topic_value(record: &Record, name: Atom) -> Value {
    let value = record.value(name);
    if value.is_not_loaded() {
        record.calculations.get_atom(name).cloned().unwrap_or(value)
    } else {
        value
    }
}
fn is_publishable(value: &Value, resource: Resource) -> bool {
    let reason = match value {
        Value::Nil => return false,
        Value::NotLoaded(field) => format!("`{}` is not loaded", field.field),
        Value::ForbiddenField(field) => format!("`{}` is an `Ash.ForbiddenField`", field.field),
        _ => return true,
    };
    log(LogLevel::Warn, &format!("Not publishing notification for {resource:?} because {reason}"));
    false
}
