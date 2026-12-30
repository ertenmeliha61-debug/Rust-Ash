//! Dispatch of notifications (`Ash.Notifier`).

use super::dependencies;
use super::*;
use crate::atom;
use crate::tracer::{self, SpanType, telemetry};

pub use super::dependencies::notifier_calculation_query;

/// The notifiers of a resource, followed by the ones that were added to an action.
pub fn notifiers_of(resource: Resource, action: Option<&Action>) -> Vec<&'static dyn Notifier> {
    let dsl = &resource.def().dsl;
    let of_extensions = dsl.extensions.iter().filter_map(|extension| extension.notifier());
    let all = (dsl.notifiers.iter().copied())
        .chain(of_extensions)
        .chain(dsl.simple_notifiers.iter().copied())
        .chain(action.into_iter().flat_map(|a| a.notifiers.iter().copied()));
    unique(all)
}
fn unique(
    notifiers: impl IntoIterator<Item = &'static dyn Notifier>,
) -> Vec<&'static dyn Notifier> {
    let mut found: Vec<&'static dyn Notifier> = vec![];
    for notifier in notifiers {
        if !found.iter().any(|n| n.name() == notifier.name()) {
            found.push(notifier);
        }
    }
    found
}
/// Whether a notifier of an action needs to know the original data, which prevents fully atomic
/// updates.
pub fn requires_original_data(resource: Resource, action: &Action) -> bool {
    let notifiers = notifiers_of(resource, Some(action));
    notifiers.iter().any(|n| n.requires_original_data(resource, action))
}

/// Sends notifications to the notifiers of their resource and action, one resource after the other.
/// Inside of a transaction nothing is sent, and all of them are returned to be sent later.
pub fn notify(notifications: Vec<Notification>) -> Vec<Notification> {
    let mut by_resource: Vec<(Option<Resource>, Vec<Notification>)> = vec![];
    for notification in notifications {
        if notification.for_.as_ref().is_some_and(Vec::is_empty) {
            continue;
        }
        let resource = notification.resource;
        match by_resource.iter_mut().find(|(other, _)| *other == resource) {
            Some((_, group)) => group.push(notification),
            None => by_resource.push((resource, vec![notification])),
        }
    }
    let (unsent, to_send): (Vec<_>, Vec<_>) = by_resource
        .into_iter()
        .partition(|(resource, _)| resource.is_some_and(crate::data_layer::in_transaction));
    to_send.into_iter().flat_map(|(_, group)| group).for_each(send);
    unsent.into_iter().flat_map(|(_, group)| group).collect()
}

fn send(mut notification: Notification) {
    let notifiers = match (&notification.for_, notification.resource) {
        (Some(notifiers), _) => unique(notifiers.iter().copied()),
        (None, Some(resource)) => notifiers_of(resource, None),
        (None, None) => vec![],
    };
    if notifiers.is_empty() {
        return;
    }
    let data = dependencies::load(&mut notification, &notifiers);
    notification.from = Some(std::thread::current().id());
    for notifier in notifiers {
        send_to(notifier, &data.enrich(&notification, notifier.name()));
    }
}

fn send_to(notifier: &'static dyn Notifier, notification: &Notification) {
    let resource = notification.resource;
    let domain = notification.domain.or_else(|| resource.and_then(|r| r.domain()));
    let private = notification.changeset.as_ref().map(|c| &c.private);
    let metadata = || {
        crate::map! {
            domain: domain,
            notifier: notifier.name(),
            resource: resource,
            resource_short_name: resource.map(|r| r.short_name()),
            actor: notification.actor.clone().or_else(|| private.and_then(|p| p.actor.clone())),
            tenant: notification.changeset.as_ref().and_then(|c| c.tenant.clone()),
            action: notification.action_name(),
            "authorize?": private.and_then(|p| p.authorize),
        }
    };
    let name = || match (domain, resource) {
        (Some(domain), Some(resource)) => domain.span_name(resource, atom!("notifier")),
        (_, Some(resource)) => format!("{}.notifier", resource.trace_name()),
        _ => "notifier".into(),
    };
    let tracers = private.map(|p| p.tracer.as_slice()).unwrap_or_default();
    tracer::span(tracers, SpanType::Notifier, name, metadata, || {
        telemetry::span(&["ash", "notifier"], metadata, || notifier.notify(notification))
    })
}

/// Sends notifications, and complains about the ones that could not be sent.
pub(crate) fn notify_and_warn(notifications: Vec<Notification>) -> crate::Result<()> {
    let mut unsent = notify(notifications);
    while let Some(first) = unsent.first() {
        let (resource, action) = (first.resource, first.action.clone());
        let (same, rest) = unsent
            .into_iter()
            .partition::<Vec<_>, _>(|n| n.resource == resource && n.action == action);
        if let (Some(resource), Some(action)) = (resource, action) {
            crate::actions::helpers::warn_missed(resource, &action, &same)?;
        }
        unsent = rest;
    }
    Ok(())
}
