//! The part of managing `belongs_to` relationships that has to happen before the action: the
//! foreign key is an attribute of the record that is written.

use super::lookup::before_write;
use super::{Manager, Match, Missing, NoMatch, batches, load_relationship, matching, related};
use crate::gettext::error_message;
use crate::notifier::Notification;
use crate::resource::{ActionType, RelationshipType};
use crate::{AshError, Atom, Changeset, Map, Opts, Record, Result, Value, atom, map};

impl Manager<'_> {
    /// The record that was looked up (`found`) or `created` for this batch before the action.
    pub(super) fn belongs_to_state(&self, state: &str) -> Option<Record> {
        if self.relationship.type_ != RelationshipType::BelongsTo {
            return None;
        }
        let states = self.changeset.private.extra.get_atom(atom!("managed_belongs_to"))?;
        states
            .get_field(self.relationship.name)?
            .as_map()?
            .get(&Value::from(self.batch))?
            .get_field(state)?
            .as_record()
            .cloned()
    }
}

/// What happened to the foreign key.
enum Outcome {
    Nothing,
    Clear,
    Found(Record),
    Created(Record, Vec<Notification>),
}

/// Looks up or creates the records that the source will belong to, and sets the foreign keys.
/// Errors about the input are added to the changeset.
pub(crate) fn setup_belongs_to(
    mut changeset: Changeset,
    opts: &Opts,
) -> Result<(Changeset, Vec<Notification>)> {
    let mut notifications = vec![];
    let subject = changeset.clone();
    let belongs_to = batches(&subject, |relationship, opts| {
        relationship.type_ != RelationshipType::BelongsTo || opts.ignore || opts.handled
    });
    for (relationship, inputs, manage_opts, batch) in belongs_to {
        let name = relationship.name;
        let manager = Manager::new(relationship.clone(), &subject, manage_opts, opts, batch)?;
        if changeset.action_type == ActionType::Update
            && let Some(data) = changeset.data_record().cloned()
        {
            let authorize = manager.authorize;
            let data = load_relationship(data, &relationship, &changeset, opts, authorize)?;
            changeset.data = crate::changeset::ChangesetData::Record(Box::new(data));
        }
        let input = inputs.first().filter(|input| !input.is_nil());
        if input.is_none() && manager.instructions.on_missing != Missing::Ignore {
            changeset = set_foreign_key(changeset, &manager, Value::Nil)
                .after_action_first(move |_, record: Record| Ok(record.with(name, Value::Nil)));
        }
        let Some(input) = input else { continue };

        let outcome = prepare(&manager, &changeset, input);
        let (state, record) = match outcome {
            Ok(Outcome::Nothing) => continue,
            Ok(Outcome::Clear) => {
                changeset = set_foreign_key(changeset, &manager, Value::Nil);
                continue;
            }
            Ok(Outcome::Found(record)) => ("found", record),
            Ok(Outcome::Created(record, new)) => {
                notifications.extend(new);
                ("created", record)
            }
            Err((error, path)) => {
                changeset = changeset.add_error_at(error, &path);
                changeset = remember(changeset, "managed_belongs_to_errors", map! { (name): true });
                break;
            }
        };
        let value = record.value(relationship.destination_attribute());
        let entry = Map::new().with(name, batch_entry(batch, state, record));
        changeset = set_foreign_key(changeset, &manager, value);
        changeset = remember(changeset, "managed_belongs_to", entry);
    }
    let mut changeset = validate_required_belongs_to(changeset, false);
    let all = changeset.relationships.values_mut().flatten();
    all.for_each(|(_, opts)| opts.handled = true);
    Ok((changeset, notifications))
}
fn batch_entry(batch: usize, state: &str, record: Record) -> Map {
    let mut entry = Map::new();
    entry.insert(batch, Map::new().with(state, record));
    entry
}
/// Keeps something in the private context, for the part that runs after the action.
fn remember(changeset: Changeset, key: &str, entry: Map) -> Changeset {
    changeset.set_context(map! { private: Map::new().with(key, entry) })
}
fn set_foreign_key(changeset: Changeset, manager: &Manager<'_>, value: Value) -> Changeset {
    if manager.relationship.no_attributes {
        return changeset;
    }
    changeset.force_change_attribute(manager.relationship.source_attribute(), value)
}

/// An error, and where in the input it is placed.
type InputError = (AshError, Vec<Value>);

fn prepare(
    manager: &Manager<'_>,
    changeset: &Changeset,
    input: &Value,
) -> Result<Outcome, InputError> {
    let original = changeset.data_record().map(|data| related(data, manager.relationship.name));
    let original = original.unwrap_or_default();
    if manager.index(&original).find(input).is_some() {
        // Everything else happens after the action.
        return Ok(match manager.instructions.on_match {
            Match::Destroy(_) | Match::Unrelate(_) => Outcome::Clear,
            _ => Outcome::Nothing,
        });
    }
    let Some(lookup) = &manager.instructions.on_lookup else { return create(manager, input) };
    if let Some(record) = matching::as_destination(input, &manager.relationship) {
        return Ok(Outcome::Found(record.clone()));
    }
    let destination = manager.relationship.destination();
    let keys = matching::lookup_key(input, &manager.keys)
        .and_then(|keys| crate::filter::get_filter(destination, &keys.into()).ok());
    let Some(keys) = keys else { return create(manager, input) };
    let query = manager.lookup_query(lookup, keys, &before_write(changeset));
    match crate::read_one(query, ()) {
        Ok(Some(record)) => Ok(Outcome::Found(record)),
        Ok(None) => create(manager, input),
        Err(error) => Err((manager.crumb(error, "lookup"), input_path(manager))),
    }
}
fn create(manager: &Manager<'_>, input: &Value) -> Result<Outcome, InputError> {
    match &manager.instructions.on_no_match {
        NoMatch::Error if manager.instructions.on_lookup.is_some() => {
            let error = manager.crumb(manager.not_found(input), "create");
            Err((error, input_path(manager)))
        }
        NoMatch::Error => {
            let error = manager.invalid(error_message("changes would create a new related record"));
            Err((manager.crumb(error, "create"), vec![]))
        }
        NoMatch::Create(action) => match manager.create_destination(*action, input, None) {
            Ok((record, notifications)) => Ok(Outcome::Created(record, notifications)),
            Err(error) => Err((manager.crumb(error, "create"), input_path(manager))),
        },
        _ => Ok(Outcome::Nothing),
    }
}
fn input_path(manager: &Manager<'_>) -> Vec<Value> {
    let id = manager.opts.meta.get_name(atom!("id")).cloned();
    vec![id.unwrap_or_else(|| manager.relationship.name.into())]
}

/// Requires the foreign keys of `belongs_to` relationships that may not be `nil`. Without
/// `everything`, only the relationships that are managed are checked.
pub(crate) fn validate_required_belongs_to(
    mut changeset: Changeset,
    everything: bool,
) -> Changeset {
    if !changeset.valid {
        return changeset;
    }
    let failed = changeset.private.extra.get_atom(atom!("managed_belongs_to_errors")).cloned();
    let has_failed = |name: Atom| failed.as_ref().is_some_and(|f| f.field(name).is_truthy());
    for relationship in changeset.resource.relationships() {
        let name = relationship.name;
        if relationship.type_ == RelationshipType::BelongsTo
            && !relationship.allow_nil
            && (everything || changeset.relationships.contains_key(&name))
            && !has_failed(name)
            && changeset.get_attribute(relationship.source_attribute()).is_nil()
        {
            changeset = changeset.add_error(AshError::required(name, "relationship"));
        }
    }
    changeset
}
