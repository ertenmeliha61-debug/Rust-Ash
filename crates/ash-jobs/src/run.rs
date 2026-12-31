//! Running one job.

use crate::call::{Call, Decoded, dump_key, find};
use crate::entry::{Entry, KeyUntil};
use crate::section::{Plan, PlanKind};
use crate::store::Store;
use ash::opts::StreamStrategy;
use ash::prelude::*;
use ash::resource::ActionType;
use serde_json::Value as Json;

/// How a job has ended.
pub(crate) enum Outcome {
    Done,
    Failed(String),
    /// Trying again does not help.
    Dead(String),
    /// There is nothing to do any more.
    Cancelled(String),
}

/// Runs the action of a job in this thread.
pub(crate) fn run(entry: &Entry, plans: &[Plan], store: &dyn Store) -> Outcome {
    let Some(resource) = Resource::lookup(entry.resource) else {
        return Outcome::Failed(format!("there is no resource `{}`", entry.resource));
    };
    let Some(action) = resource.action(entry.action) else {
        return Outcome::Dead(format!("there is no action `{}` any more", entry.action));
    };
    let plan = plans.iter().find(|plan| {
        plan.resource == resource && plan.action == entry.action && Some(plan.name) == entry.trigger
    });
    let result = Call::decode(resource, action, &entry.call.0).and_then(|call| match call {
        Decoded::Gone(who) => {
            Ok(Outcome::Dead(format!("the {who} of this job does not exist any more")))
        }
        Decoded::Call(call) if call.scan => match plan {
            Some(plan) => add_for_records(plan, call.tenant, store).map(|()| Outcome::Done),
            None => Ok(Outcome::Cancelled("there is no such trigger any more".into())),
        },
        Decoded::Call(call) => call_action(resource, action, call, plan, entry),
    });
    result.unwrap_or_else(|error| Outcome::Failed(message(&error)))
}
fn call_action(
    resource: Resource,
    action: &Action,
    call: Call,
    plan: Option<&Plan>,
    entry: &Entry,
) -> Result<Outcome> {
    // Whoever has added a job without an actor was allowed to.
    let mut opts = Opts::new().authorize(call.actor.is_some()).action(action.name);
    opts.actor = call.actor;
    opts.tenant = call.tenant.clone();
    opts.context = Some(map! { shared: map! { job_id: entry.id.as_str() } });
    let input = call.input;
    match action.type_ {
        ActionType::Action => {
            opts.action = None;
            let input = ActionInput::for_action(resource, action.name, input, opts);
            ash::run_action(input, ())?;
        }
        ActionType::Create => drop(ash::create_input(resource, input, opts)?),
        ActionType::Read => {
            opts.action = None;
            ash::read(Query::new(resource).for_read(action.name, input, opts), ())?;
        }
        ActionType::Update | ActionType::Destroy => {
            let condition = plan.and_then(|plan| match &plan.kind {
                PlanKind::Trigger { condition } => Some(condition.clone()),
                PlanKind::Schedule { .. } => None,
            });
            let is_triggered = condition.is_some();
            let key = call.key.unwrap_or_default();
            let tenant = call.tenant.unwrap_or_default();
            let Some(record) = find(resource, key, condition, tenant)? else {
                let reason = "the record does not exist any more";
                let gone = Outcome::Cancelled(reason.into());
                return Ok(if is_triggered { Outcome::Done } else { gone });
            };
            if action.type_ == ActionType::Update {
                ash::update_input(&record, input, opts)?;
            } else {
                opts.action = None;
                ash::destroy(Changeset::for_destroy(record, action.name, input, opts), ())?;
            }
        }
    }
    Ok(Outcome::Done)
}
/// Adds a job for each record that a trigger is about.
fn add_for_records(plan: &Plan, tenant: Option<Value>, store: &dyn Store) -> Result<()> {
    let PlanKind::Trigger { condition } = &plan.kind else { return Ok(()) };
    let Some(action) = plan.resource.action(plan.action) else { return Ok(()) };
    let query = Query::new(plan.resource).filter(condition.clone());
    let mut opts = Opts::new().authorize(false).allow_stream_with(StreamStrategy::FullRead);
    opts.tenant = tenant.clone();
    let tenant_key = tenant_key(tenant.as_ref());
    for record in ash::stream(query, opts)? {
        let record = record?;
        let call =
            Call { key: Some(record.primary_key()), tenant: tenant.clone(), ..Call::default() };
        let call = call.encode(plan.resource, action)?;
        let mut entry = Entry::new(plan.resource.name(), plan.action, call);
        let key: Json = dump_key(&record)?;
        entry.trigger = Some(plan.name);
        entry.max_attempts = plan.max_attempts;
        entry.unique_key = Some(format!("{}{tenant_key}#{key}", plan.key()));
        entry.key_until = KeyUntil::End;
        store.add(entry)?;
    }
    Ok(())
}
/// The part of a key that keeps tenants apart.
pub(crate) fn tenant_key(tenant: Option<&Value>) -> String {
    let id = |tenant: &Value| match tenant.as_record() {
        Some(record) => Value::map(record.primary_key()).to_json(),
        None => tenant.to_json(),
    };
    tenant.map(|tenant| format!("[{}]", id(tenant))).unwrap_or_default()
}

/// What was wrong, without the values of the input, since these can be secrets.
fn message(error: &AshError) -> String {
    let without_value = |error: &&AshError| {
        let mut error = AshError::clone(error);
        error.data_mut().fields.0.retain(|(name, _)| *name != "value");
        let text = error.message_text();
        // Some have a paragraph for the value.
        text.strip_suffix("\n\nnil").unwrap_or(&text).to_owned()
    };
    let mut messages: Vec<String> = error.leaves().iter().map(without_value).collect();
    messages.dedup();
    shorten(&messages.join("; "))
}
pub(crate) fn shorten(message: &str) -> String {
    const MOST: usize = 500;
    match message.char_indices().nth(MOST) {
        Some((end, _)) => format!("{}…", &message[..end]),
        None => message.to_owned(),
    }
}
