//! The change that writes the versions.

use super::{ignored, stores_input, version_resource};
use crate::actor::{key_of, key_text};
use ash::data_layer::{self, Feature, LockType};
use ash::prelude::*;
use ash::resource::change::{BatchItem, Change};
use ash::resource::{ActionType, Attribute};
use ash::{UtcDateTime, types};

const BEFORE: &str = "ash_data_before";

/// Reads the stored values before a write, and compares them with the new ones after it. Both happen in the transaction of
/// the action, and the record stays locked in between.
#[derive(Clone, Copy, Debug)]
pub(super) struct AddVersions;
impl Change for AddVersions {
    fn name(&self) -> Atom {
        atom!("Ash.Data.History.AddVersions")
    }
    fn has_change(&self) -> bool {
        false
    }
    fn has_batch_change(&self) -> bool {
        true
    }
    fn has_before_batch(&self) -> bool {
        true
    }
    fn has_after_batch(&self) -> bool {
        true
    }
    fn temporal_safe(&self) -> bool {
        false
    }
    fn atomic(
        &self,
        _: &Changeset,
        _: &Context,
    ) -> Result<types::Atomic<ash::resource::change::AtomicChange>> {
        let reason = "the history needs the old values, which one statement does not return. Use \
                      `strategy: &[BulkStrategy::Stream]`";
        Ok(types::Atomic::NotAtomic(reason.to_owned()))
    }
    fn before_batch(&self, changesets: Vec<Changeset>, _: &Context) -> Vec<BatchItem<Changeset>> {
        let read = |changeset: Changeset| match stored(&changeset) {
            Ok(Some(before)) => changeset.put_context(BEFORE, Value::from(before)),
            Ok(None) => changeset,
            Err(error) => changeset.add_error(error),
        };
        changesets.into_iter().map(|changeset| BatchItem::Ok(read(changeset))).collect()
    }
    fn after_batch(
        &self,
        results: Vec<(Changeset, Record)>,
        context: &Context,
    ) -> Vec<BatchItem<Record>> {
        let versions: Result<Vec<Map>> = results
            .iter()
            .filter_map(|(changeset, record)| version(changeset, record, context).transpose())
            .collect();
        let added = versions.and_then(|versions| match results.first() {
            Some((changeset, _)) if !versions.is_empty() => add(changeset.resource, versions),
            _ => Ok(()),
        });
        match added {
            Ok(()) => results.into_iter().map(|(_, record)| BatchItem::Ok(record)).collect(),
            Err(error) => results.iter().map(|_| BatchItem::Error(error.clone())).collect(),
        }
    }
}
fn add(resource: Resource, versions: Vec<Map>) -> Result<()> {
    let opts = opts! { authorize: false, return_errors: true };
    ash::bulk_create(versions, version_resource(resource), "add", opts).into_result().map(|_| ())
}

/// The record as it is stored now, locked until the end of the transaction.
fn stored(changeset: &Changeset) -> Result<Option<Record>> {
    let resource = changeset.resource;
    let filter = match changeset.action_type {
        ActionType::Create if !changeset.private.upsert => return Ok(None),
        ActionType::Create => match upsert_filter(changeset) {
            Some(filter) => filter,
            None => return Ok(None),
        },
        _ => {
            let Some(record) = changeset.data_record() else { return Ok(None) };
            let equals = |(name, value): (&Value, &Value)| {
                Some(Expr::field(name.as_atom()?).eq(value.clone()))
            };
            let Some(filter) = record.primary_key().iter().filter_map(equals).reduce(Expr::and)
            else {
                return Ok(None);
            };
            filter
        }
    };
    let names = resource.attribute_names();
    let names: Vec<&str> = names.iter().map(Atom::as_str).collect();
    let mut query = Query::without_base_filter(resource)
        .select(&names)
        .set_tenant(changeset.tenant.clone())
        .filter(filter)
        .limit(1);
    if data_layer::can(resource, Feature::Lock(&LockType::ForUpdate)) {
        query = query.lock(LockType::ForUpdate);
    }
    if let Some(error) = query.to_error() {
        return Err(error);
    }
    let found = data_layer::run_query(query.data_layer_query()?, resource);
    Ok(found.map_err(AshError::from)?.pop())
}
/// What an upsert finds, if there is something.
fn upsert_filter(changeset: &Changeset) -> Option<Expr> {
    let resource = changeset.resource;
    let identity = changeset.private.upsert_identity.and_then(|name| resource.identity(name));
    let keys = identity.map_or(resource.primary_key(), |identity| &identity.keys);
    let mut filter = identity.and_then(|identity| identity.where_.clone());
    for key in keys {
        let value = changeset.get_attribute(*key);
        if value.is_nil() {
            return None;
        }
        let equals = Expr::field(*key).eq(value);
        filter = Some(match filter {
            Some(filter) => filter.and(equals),
            None => equals,
        });
    }
    filter
}

fn version(changeset: &Changeset, record: &Record, context: &Context) -> Result<Option<Map>> {
    let resource = changeset.resource;
    let Some(action) = &changeset.action else { return Ok(None) };
    if record.get_metadata("upsert_skipped").is_some_and(Value::is_truthy) {
        return Ok(None);
    }
    let before = changeset.context.get_atom(Atom::new(BEFORE)).and_then(Value::as_record);
    // Nobody else can have written a record that an upsert has just created.
    let before = before.filter(|before| before.primary_key() == record.primary_key());
    let is_gone = action.type_ == ActionType::Destroy && !action.soft;
    let ignored = ignored(resource);
    let mut changes = Map::new();
    for attribute in resource.attributes() {
        if attribute.primary_key || ignored.contains(&attribute.name) {
            continue;
        }
        let value = |record: &Record| {
            record.get(attribute.name).filter(|value| !value.is_not_loaded()).cloned()
        };
        let from = before.and_then(value).unwrap_or(Value::Nil);
        let to = match is_gone {
            true => Value::Nil,
            false => value(record).unwrap_or_else(|| changeset.get_attribute(attribute.name)),
        };
        if from != to {
            changes.insert(attribute.name.as_str(), difference(attribute, from, to)?);
        }
    }
    let was_updated = action.is_update_like() || before.is_some();
    if changes.is_empty() && was_updated && !is_gone {
        return Ok(None);
    }
    let shared = changeset.context.get_atom(atom!("shared")).and_then(Value::as_map);
    let request_id = shared.and_then(|shared| shared.get_atom(atom!("request_id")));
    let actor = context.actor.as_ref().filter(|actor| !actor.is_nil());
    let input = stores_input(resource).then(|| input(changeset, action));
    Ok(Some(map! {
        resource: resource.name().as_str(),
        key: key_text(&record.primary_key()),
        action: action.name.as_str(),
        action_type: action.type_.as_str(),
        at: UtcDateTime::now(),
        actor_resource: actor.and_then(Value::as_record).map(|actor| actor.resource.name().to_string()),
        actor_key: actor.and_then(key_of),
        tenant: changeset.to_tenant.as_ref().filter(|tenant| !tenant.is_nil()).map(Value::to_string),
        request_id: request_id.map(Value::to_string),
        changes: changes,
        input: input,
    }))
}
fn difference(attribute: &Attribute, from: Value, to: Value) -> Result<Value> {
    if attribute.sensitive {
        return Ok(json_map([("changed", Value::Bool(true))]));
    }
    let dump = |value: Value| {
        let dumped = types::dump_to_embedded(&attribute.type_, value, &attribute.constraints);
        // As it is read from a database, also when the versions are in memory.
        dumped.map(|value| Value::from(value.to_json())).map_err(|_| {
            let message =
                format!("`{}` can not be kept as JSON. Add it to `ignore`", attribute.name);
            AshError::framework(message)
        })
    };
    Ok(json_map([("from", dump(from)?), ("to", dump(to)?)]))
}
/// JSON has texts as keys, so that the versions look the same before and after they were stored.
fn json_map<const N: usize>(entries: [(&str, Value); N]) -> Value {
    let mut map = Map::new();
    for (name, value) in entries {
        map.insert(name, value);
    }
    Value::map(map)
}
/// What the caller has sent. Values that are sensitive, or that nobody knows, are left out.
fn input(changeset: &Changeset, action: &Action) -> Value {
    let mut known = Map::new();
    for (name, value) in changeset.params.iter() {
        let name = name.to_string();
        let sensitive =
            match (action.argument(name.as_str()), changeset.resource.attribute(name.as_str())) {
                (Some(argument), _) => argument.sensitive,
                (None, Some(attribute)) => attribute.sensitive,
                (None, None) => true,
            };
        let value = match sensitive {
            true => Value::from("(hidden)"),
            false => Value::from(value.to_json()),
        };
        known.insert(name, value);
    }
    Value::map(known)
}
