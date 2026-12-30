//! Metadata, selection and identity of records (functions of `Ash.Resource` in Elixir).

use crate::page::{Page, Results};
use crate::value::RecordState;
use crate::{AshError, Atom, ErrorKind, Map, Record, Resource, Result, Value};
use std::sync::Arc;

impl Record {
    /// Merges a map into the metadata, including nested maps (`Ash.Resource.set_metadata/2`).
    pub fn set_metadata(&mut self, metadata: impl Into<Map>) -> &mut Self {
        self.metadata = std::mem::take(&mut self.metadata).deep_merge(metadata.into());
        self
    }
    /// Builder style [`Record::set_metadata`].
    pub fn with_metadata(mut self, metadata: impl Into<Map>) -> Self {
        self.set_metadata(metadata);
        self
    }
    /// The metadata at a path of keys, `nil` when there is none.
    pub fn get_metadata_path(&self, path: &[&str]) -> Value {
        let Some((first, rest)) = path.split_first() else {
            return Value::from(&self.metadata);
        };
        let rest: Vec<Value> = rest.iter().map(|key| Value::from(*key)).collect();
        self.get_metadata(*first).map_or(Value::Nil, |value| value.get_path(&rest))
    }
    /// Sets where the record comes from (`Ash.Resource.set_meta/2`).
    pub fn set_state(&mut self, state: RecordState) -> &mut Self {
        self.state = state;
        self
    }

    /// Whether a field was selected or loaded. A field that field policies hide was not.
    pub fn is_selected(&self, field: impl Into<Atom>) -> bool {
        !matches!(self.get(field), Some(Value::NotLoaded(_) | Value::ForbiddenField(_)))
    }
    /// [`Record::is_selected`] that also accepts fields hidden by field policies.
    pub fn is_selected_or_forbidden(&self, field: impl Into<Atom>) -> bool {
        !matches!(self.get(field), Some(Value::NotLoaded(_)))
    }

    /// Whether both have the same, complete primary key (`primary_key_matches?/2`).
    pub fn primary_key_matches(&self, other: &Record) -> bool {
        self.resource == other.resource && self.resource.primary_key_matches(self, other)
    }

    /// Takes back a load: the field at the end of the path is not loaded anymore
    /// (`Ash.Resource.unload/2`). Follows relationships, also through pages and lists.
    pub fn unload(mut self, path: &[&str]) -> Self {
        let Some((field, rest)) = path.split_first() else { return self };
        let field = Atom::new(field);
        if rest.is_empty() {
            if let Some(default) = self.resource.default_fields().get(&field) {
                self.fields.insert(field, default.clone());
            }
        } else if let Some(value) = self.fields.get_mut(&field) {
            *value = unload_value(std::mem::take(value), rest);
        }
        self
    }
    /// [`Record::unload`] for several paths.
    pub fn unload_many(self, paths: &[&[&str]]) -> Self {
        paths.iter().fold(self, |record, path| record.unload(path))
    }
}

impl Resource {
    /// Checks that every key is a public attribute, or an argument of any action
    /// (`MyResource.input/1`).
    pub fn input(&self, values: impl Into<Map>) -> Result<Map> {
        let arguments = self.actions().iter().flat_map(|action| &action.arguments);
        let mut names: Vec<Atom> = arguments.map(|argument| argument.name).collect();
        names.extend(self.public_attributes().map(|attribute| attribute.name));
        self.check_input(None, &names, values.into())
    }
    /// Checks that every key is accepted by an action (`MyResource.input/2`).
    pub fn input_for(&self, action: impl Into<Atom>, values: impl Into<Map>) -> Result<Map> {
        let name = action.into();
        let action = self.action(name).ok_or_else(|| {
            AshError::new(ErrorKind::NoSuchAction).resource(*self).with("action", name)
        })?;
        self.check_input(Some(name), action.accepted(), values.into())
    }
    fn check_input(&self, action: Option<Atom>, names: &[Atom], values: Map) -> Result<Map> {
        let is_known =
            |key: &&Value| key.as_text().is_some_and(|key| names.iter().any(|n| *n == *key));
        let unknown = values.keys().find(|key| !is_known(key)).cloned();
        match unknown {
            Some(unknown) => Err(AshError::new(ErrorKind::NoSuchInput)
                .resource(*self)
                .with("action", action)
                .with("input", unknown)
                .with("inputs", names)),
            None => Ok(values),
        }
    }
}

/// Takes back a load on a record, list of records or page in a value.
pub fn unload_value(value: Value, path: &[&str]) -> Value {
    match value {
        Value::Record(record) => Value::from(Arc::unwrap_or_clone(record).unload(path)),
        Value::List(items) => Value::list(
            Arc::unwrap_or_clone(items)
                .into_iter()
                .map(|item| unload_value(item, path))
                .collect::<Vec<_>>(),
        ),
        Value::Opaque(opaque) => match opaque.downcast_ref::<Page>() {
            Some(page) => Value::opaque(page.clone().unload(path)),
            None => Value::Opaque(opaque),
        },
        other => other,
    }
}
impl Page {
    /// [`Record::unload`] for every record of the page.
    pub fn unload(mut self, path: &[&str]) -> Self {
        self.results = self.results.into_iter().map(|record| record.unload(path)).collect();
        self
    }
}
impl Results {
    /// [`Record::unload`] for every record.
    pub fn unload(self, path: &[&str]) -> Self {
        match self {
            Results::List(records) => {
                Results::List(records.into_iter().map(|record| record.unload(path)).collect())
            }
            Results::Page(page) => Results::Page(Box::new(page.unload(path))),
        }
    }
}
