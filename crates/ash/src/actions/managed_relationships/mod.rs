//! Managed relationships: turns the input given to `manage_relationship` into actions on related
//! records, before and after the action itself.

mod belongs_to;
mod bulk;
mod lookup;
mod matching;
mod nested;
mod options;
mod remove;
mod write;

pub(crate) use belongs_to::{setup_belongs_to, validate_required_belongs_to};
use matching::RelatedIndex;
pub use matching::identifying_keys;
pub use options::{Instructions, Lookup, Match, Missing, NoMatch, RelatedAction};

use crate::changeset::ManageOpts;
use crate::config::{LogLevel, log};
use crate::error::to_ash_error;
use crate::notifier::Notification;
use crate::process::is_rolled_back;
use crate::resource::{ActionType, Relationship, RelationshipType};
use crate::{AshError, Atom, Changeset, ErrorKind, Map, Opts, Record, Result, Value, atom};
use std::sync::Arc;

/// Everything that is needed to manage one batch of input for a relationship.
struct Manager<'a> {
    relationship: Arc<Relationship>,
    /// The changeset of the source.
    changeset: &'a Changeset,
    opts: &'a ManageOpts,
    /// Authorize related actions, which is only done when the source is authorized as well.
    authorize: bool,
    actor: Option<Value>,
    instructions: Instructions,
    /// What identifies the related records.
    keys: Vec<Vec<Atom>>,
    /// The position of this batch among the batches of the relationship.
    batch: usize,
}

/// The related records while they are being managed, oldest first.
#[derive(Default)]
struct Current {
    /// With the position of the input that they belong to, when that decides their order.
    records: Vec<(Option<usize>, Record)>,
}
impl Current {
    fn push(&mut self, record: Record, position: Option<usize>) {
        self.records.push((position, record));
    }
    /// Records that were managed in input order follow the ones that were not touched.
    fn into_records(self) -> Vec<Record> {
        let by_position = self.records.last().is_some_and(|(position, _)| position.is_some());
        if !by_position {
            return self.records.into_iter().map(|(_, record)| record).collect();
        }
        let (mut managed, untouched): (Vec<_>, Vec<_>) =
            self.records.into_iter().partition(|(position, _)| position.is_some());
        managed.sort_by_key(|(position, _)| *position);
        untouched.into_iter().rev().chain(managed).map(|(_, record)| record).collect()
    }
}

/// Batches of input with a relationship, in the order in which they are managed.
fn batches(
    changeset: &Changeset,
    skip: impl Fn(&Relationship, &ManageOpts) -> bool,
) -> Vec<(Arc<Relationship>, &[Value], &ManageOpts, usize)> {
    let mut batches = vec![];
    for (name, inputs) in &changeset.relationships {
        let Some(relationship) = changeset.resource.relationship(*name) else { continue };
        let kept = inputs.iter().filter(|(_, opts)| !skip(relationship, opts));
        for (index, (input, opts)) in kept.enumerate() {
            batches.push((relationship.clone(), input.as_slice(), opts, index));
        }
    }
    batches.sort_by_key(|(_, _, opts, _)| {
        opts.meta.get_name(atom!("order")).cloned().unwrap_or(Value::Nil)
    });
    batches
}

impl<'a> Manager<'a> {
    fn new(
        relationship: Arc<Relationship>,
        changeset: &'a Changeset,
        opts: &'a ManageOpts,
        action_opts: &Opts,
        batch: usize,
    ) -> Result<Self> {
        let instructions = Instructions::new(&relationship, opts)?;
        let keys = identifying_keys(&relationship, opts)?;
        Ok(Manager {
            relationship,
            changeset,
            opts,
            authorize: action_opts.authorize == Some(true) && opts.authorize,
            actor: action_opts.actor.clone(),
            instructions,
            keys,
            batch,
        })
    }

    fn crumb(&self, error: AshError, action: &str) -> AshError {
        crumb(error, &self.relationship, action)
    }
    /// The name that errors about the input are placed under.
    fn error_path(&self) -> Vec<Value> {
        match (&self.opts.error_path, self.opts.meta.get_name(atom!("id"))) {
            (Some(path), _) => path.clone(),
            (None, Some(id)) => vec![id.clone()],
            (None, None) => vec![self.relationship.name.into()],
        }
    }
    /// Says which input an error is about. Errors about the relationship as a whole have no path.
    fn input_error(&self, error: AshError, position: usize) -> AshError {
        let error = self.crumb(error, "manage");
        if error.kind() == ErrorKind::InvalidRelationship {
            return error;
        }
        let mut path = self.error_path();
        if self.opts.error_path.is_none() && self.opts.inputs_was_list != Some(false) {
            path.push(Value::from(position));
        }
        error.at_path(&path)
    }
    fn invalid(&self, message: &str) -> AshError {
        AshError::new(ErrorKind::InvalidRelationship)
            .with("relationship", self.relationship.name)
            .message(message)
    }
    fn log(&self, action: &str, error: Option<&AshError>) {
        if !self.opts.debug {
            return;
        }
        let message = match error {
            None => format!("{action} success"),
            Some(error) => format!("Failed to {action}\n\n{error}\n"),
        };
        log(
            LogLevel::Debug,
            &format!(
                "Managed Relationship Debug, {:?}{:?} with action {}: {message}.",
                self.changeset.resource,
                self.relationship.name,
                self.changeset.action.as_ref().map_or("nil", |a| a.name.as_str()),
            ),
        );
    }
    /// Reports the outcome of a nested action.
    fn logged<T>(&self, action: &str, result: Result<T>) -> Result<T> {
        self.log(action, result.as_ref().err());
        result
    }

    fn join_relationship(&self) -> Result<Arc<Relationship>> {
        let source = self.relationship.source();
        self.relationship
            .join_relationship
            .and_then(|name| source.relationship(name).cloned())
            .ok_or_else(|| {
                AshError::framework(format!("{:?} has no join relationship", self.relationship))
            })
    }

    /// Manages the input of a to-many relationship. Errors about several inputs are collected.
    fn manage_many(
        &self,
        source: &Record,
        inputs: &[Value],
    ) -> Result<(Vec<Record>, Vec<Notification>)> {
        let original = related(source, self.relationship.name);
        let index = self.index(&original);
        let (mut current, mut notifications) = self
            .remove_missing(source, &original, &index, inputs)
            .map_err(|error| self.input_error(error, 0))?;
        if self.creates_in_bulk() {
            self.manage_in_bulk(source, &index, inputs, &mut current, &mut notifications)?;
        } else {
            let mut errors = vec![];
            for (position, input) in inputs.iter().enumerate() {
                let managed = self.manage_input(source, &index, input, &mut current, None);
                match managed.map_err(|error| self.input_error(error, position)) {
                    Ok(new) => prepend(&mut notifications, new),
                    // What ended the transaction is all that counts.
                    Err(error) if is_rolled_back() => return Err(error),
                    Err(error) => errors.push(error),
                }
            }
            fail_with(errors)?;
        }
        let mut records = current.into_records();
        if let Some(key) = self.opts.order_is_key {
            records.sort_by_key(|record| record.value(key));
        }
        Ok((records, notifications))
    }

    fn manage_one(
        &self,
        source: &Record,
        inputs: &[Value],
    ) -> Result<(Option<Record>, Vec<Notification>)> {
        // The foreign key of the source already changed, so its current value is not the original.
        let original = match self.changeset.data_record() {
            Some(data) if self.relationship.type_ == RelationshipType::BelongsTo => {
                related(data, self.relationship.name)
            }
            _ => related(source, self.relationship.name),
        };
        let index = self.index(&original);
        let (mut current, mut notifications) = self
            .remove_missing(source, &original, &index, inputs)
            .map_err(|error| self.whole_error(error))?;
        for input in inputs {
            let new = self
                .manage_input(source, &index, input, &mut current, None)
                .map_err(|error| self.input_error(self.crumb(error, "manage"), 0))?;
            prepend(&mut notifications, new);
        }
        Ok((current.records.pop().map(|(_, record)| record), notifications))
    }
    fn whole_error(&self, error: AshError) -> AshError {
        let error = self.crumb(error, "manage");
        if error.kind() == ErrorKind::InvalidRelationship {
            error
        } else {
            error.at_path(&self.error_path())
        }
    }

    /// Follows the instructions for one input. Returns the notifications of the actions it ran.
    fn manage_input(
        &self,
        source: &Record,
        index: &RelatedIndex<'_>,
        input: &Value,
        current: &mut Current,
        position: Option<usize>,
    ) -> Result<Vec<Notification>> {
        match self.find_match(index, input) {
            Some(found) => self.handle_match(source, found, input, current, position),
            None => self.handle_no_match(source, input, current, position),
        }
    }
    fn index<'r>(&self, original: &'r [Record]) -> RelatedIndex<'r> {
        let any = self.instructions.on_no_match == NoMatch::Match && !self.relationship.is_many();
        RelatedIndex::new(original, &self.keys, &self.relationship, any)
    }
    /// The related record that an input is about, unless the instructions say to ignore that.
    fn find_match<'r>(&self, index: &RelatedIndex<'r>, input: &Value) -> Option<&'r Record> {
        if self.instructions.on_match == Match::NoMatch { None } else { index.find(input) }
    }
}

fn crumb(error: AshError, relationship: &Relationship, action: &str) -> AshError {
    error.bread_crumb(format!(
        "Managed relationship {action}: {}.{}",
        relationship.source, relationship.name
    ))
}
fn prepend(all: &mut Vec<Notification>, mut new: Vec<Notification>) {
    new.append(all);
    *all = new;
}
fn fail_with(errors: Vec<AshError>) -> Result<()> {
    if errors.is_empty() { Ok(()) } else { Err(to_ash_error(errors)) }
}
/// The loaded records of a relationship.
fn related(record: &Record, relationship: Atom) -> Vec<Record> {
    record.related_list(relationship)
}
/// The part of the context that nested actions inherit.
fn shared_context(changeset: &Changeset) -> Map {
    match changeset.context.get_atom(atom!("shared")) {
        Some(shared) => Map::new().with(atom!("shared"), shared.clone()),
        None => Map::new(),
    }
}

/// Loads the current related records of a record that was written, where the instructions need them.
pub(crate) fn load(
    mut record: Record,
    changeset: &Changeset,
    opts: &Opts,
    related_at_creation: bool,
) -> Result<Record> {
    let creating = changeset.action_type == ActionType::Create;
    for (name, inputs) in &changeset.relationships {
        let Some(relationship) = changeset.resource.relationship(*name) else { continue };
        let could_be_related = related_at_creation || relationship.could_be_related_at_creation;
        let mut needed = false;
        let mut authorize = false;
        for (_, manage_opts) in inputs {
            let instructions = Instructions::new(relationship, manage_opts)?;
            if instructions.must_load(creating, could_be_related) {
                needed = true;
                authorize |= manage_opts.authorize;
            }
        }
        if needed {
            let authorize = authorize && opts.authorize == Some(true);
            record = load_relationship(record, relationship, changeset, opts, authorize)?;
        }
    }
    Ok(record)
}
fn load_relationship(
    record: Record,
    relationship: &Relationship,
    changeset: &Changeset,
    opts: &Opts,
    authorize: bool,
) -> Result<Record> {
    let mut load_opts = Opts::new().authorize(authorize).context(shared_context(changeset));
    load_opts.actor = opts.actor.clone();
    load_opts.tenant = changeset.tenant.clone();
    load_opts.domain = changeset.domain;
    crate::load(record, relationship.name, load_opts)
        .map_err(|error| crumb(error, relationship, "load"))
}

/// Manages all relationships of a record that was written, and puts the related records into it.
pub(crate) fn manage_relationships(
    mut record: Record,
    changeset: &Changeset,
    opts: &Opts,
) -> Result<(Record, Vec<Notification>)> {
    let mut notifications = vec![];
    for (relationship, inputs, manage_opts, batch) in batches(changeset, |_, o| o.ignore) {
        let name = relationship.name;
        let mut manager = Manager::new(relationship.clone(), changeset, manage_opts, opts, batch)?;
        let (value, new) = if relationship.is_many() {
            let (records, new) = manager.manage_many(&record, inputs)?;
            (Value::list(records), new)
        } else {
            manager.keys = matching::all_keys(relationship.destination());
            let (related, new) = manager.manage_one(&record, inputs)?;
            (Value::from(related), new)
        };
        record.put(name, value);
        // The join records changed, but were not loaded.
        if let Some(join) = relationship.join_relationship
            && let Some(default) = changeset.resource.default_fields().get(&join)
        {
            record.put(join, default.clone());
        }
        prepend(&mut notifications, new);
    }
    Ok((record, notifications))
}
