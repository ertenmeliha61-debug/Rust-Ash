//! Adding of errors.

use super::*;
use crate::error::{ErrorInput, HandledErrors, TypeError};
use crate::{ErrorKind, Keyword};

/// What an error is about, for choosing the kind of error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InputKind {
    Attribute,
    Argument,
}

impl Changeset {
    /// Adds an error, which makes the changeset invalid. A text or a keyword list with `field` and
    /// `message` works as well.
    pub fn add_error(self, error: impl Into<AshError>) -> Self {
        self.add_error_at(error, &[])
    }
    /// Adds an error whose path starts with `path`.
    ///
    /// Plain messages become `InvalidChanges` errors. Keyword lists with a `field` become
    /// `InvalidAttribute` errors, other ones `InvalidChanges`. A class error is added as it is.
    pub fn add_error_at(self, error: impl Into<AshError>, path: &[Value]) -> Self {
        let error = error.into();
        let error = match error.input_kind() {
            Some(ErrorInput::Message) => error_from_message(error),
            Some(ErrorInput::Keyword) => error_from_keyword(error),
            None => error,
        };
        self.handle_error(error.at_path(path))
    }
    /// [`Changeset::add_error`] for many errors.
    pub fn add_errors(self, errors: Vec<AshError>) -> Self {
        errors.into_iter().fold(self, |changeset, error| changeset.add_error(error))
    }
    /// Sets a function that every error added from now on goes through. It returns the error or
    /// errors to use in its place, or none to ignore it.
    pub fn handle_errors<R: HandledErrors>(
        mut self,
        f: impl Fn(&Changeset, AshError) -> R + Send + Sync + 'static,
    ) -> Self {
        self.handle_errors = Some(Arc::new(move |c, error| f(c, error).into_handled()));
        self
    }
    /// The errors as a class error, or `None` when the changeset is valid.
    pub fn to_error(&self) -> Option<AshError> {
        if self.valid && self.errors.is_empty() {
            return None;
        }
        let mut subject = self.clone();
        let errors = std::mem::take(&mut subject.errors);
        Some(crate::error::to_error_class_for(errors, subject.into()))
    }

    fn handle_error(mut self, error: AshError) -> Self {
        // A value that could not be cast is not also missing.
        let reports_missing = error.kind() == ErrorKind::InvalidAttribute
            && error.get("required?").is_some_and(Value::is_truthy);
        if reports_missing && error.get_field().is_some_and(|f| self.invalid_keys.contains(&f)) {
            return self;
        }
        match self.handle_errors.clone() {
            // The handler sees the changeset as it was before the error.
            Some(handle) => {
                let errors = handle(&self, error);
                self.errors.extend(errors);
            }
            None => self.errors.push(error),
        }
        self.valid = false;
        self
    }

    /// Adds the error of a type for the value of an attribute or argument.
    pub(crate) fn add_invalid_errors(
        mut self,
        kind: InputKind,
        name: Atom,
        value: &Value,
        error: impl Into<TypeError>,
    ) -> Self {
        self.invalid_keys.insert(name);
        let kind = match kind {
            InputKind::Attribute => ErrorKind::InvalidAttribute,
            InputKind::Argument => ErrorKind::InvalidArgument,
        };
        let errors = crate::types::errors_for_field(error.into(), name, kind, Some(value));
        errors.into_iter().fold(self, |changeset, error| changeset.handle_error(error))
    }

    /// Adds the error of a validation, with the `message` of the validation if there is one.
    pub(crate) fn add_validation_error(self, error: AshError, message: Option<&str>) -> Self {
        if error.is_class() {
            return error.errors().iter().fold(self, |changeset, error| {
                changeset.add_validation_error(error.clone(), message)
            });
        }
        let error = match error.input_kind() {
            Some(ErrorInput::Message) => {
                return self.add_error(message.map_or(error, AshError::from));
            }
            Some(ErrorInput::Keyword) => {
                let error = match message {
                    Some(message) => error.message(message),
                    None => error,
                };
                self.validation_error_from_keyword(error)
            }
            None => match message {
                Some(message) => override_validation_message(error, message),
                None => error,
            },
        };
        self.add_error(error)
    }
    /// Unlike [`error_from_keyword`], this finds out whether the field is an argument.
    fn validation_error_from_keyword(&self, error: AshError) -> AshError {
        let Some(field) = error.get_field() else {
            return error_from_keyword(error);
        };
        let is_argument = self
            .action
            .as_ref()
            .is_some_and(|a| a.argument(field).is_some_and(|argument| argument.public));
        let fields = &error.data().fields;
        let new = if is_argument {
            rebuild(&error, ErrorKind::InvalidArgument, fields, &["field"])
        } else if self.resource.attribute(field).is_some() {
            attribute_error_from_keyword(&error)
        } else {
            let fields = fields.clone().with("fields", vec![field]);
            rebuild(&error, ErrorKind::InvalidChanges, &fields, &["fields"])
        };
        new.at_path(error.path())
    }
}

/// Makes a specific error out of one that only was a message.
fn error_from_message(error: AshError) -> AshError {
    let message = error.get_message().unwrap_or_default().to_owned();
    AshError::invalid_changes(&[], message)
}
/// `InvalidAttribute` when there is a field, `InvalidChanges` otherwise.
fn error_from_keyword(error: AshError) -> AshError {
    let fields = &error.data().fields;
    let new = if fields.has_key("field") {
        attribute_error_from_keyword(&error)
    } else {
        let fields = fields.clone().with("fields", fields.fetch("fields").wrap_list());
        rebuild(&error, ErrorKind::InvalidChanges, &fields, &["fields"])
    };
    new.at_path(error.path())
}
/// The error always shows a value, also when the keyword list has none.
fn attribute_error_from_keyword(error: &AshError) -> AshError {
    let fields = &error.data().fields;
    let value = fields.fetch("value");
    rebuild(error, ErrorKind::InvalidAttribute, fields, &["field"]).value(value)
}
/// Copies the message, value, variables and named fields of an error to an error of another kind.
fn rebuild(error: &AshError, kind: ErrorKind, fields: &Keyword, names: &[&str]) -> AshError {
    let mut new = AshError::new(kind).vars(&error.data().vars);
    for name in names.iter().chain(&["message", "value"]) {
        if let Some(value) = fields.get(*name) {
            new = new.with(*name, value.clone());
        }
    }
    new
}

/// Replaces the message of an error returned by a validation
/// (`Ash.Error.override_validation_message/2`).
pub(crate) fn override_validation_message(error: AshError, message: &str) -> AshError {
    if error.is_class() {
        let errors: Vec<AshError> = error
            .errors()
            .iter()
            .map(|error| override_validation_message(error.clone(), message))
            .collect();
        return crate::error::to_error_class(errors);
    }
    let fields = &error.data().fields;
    let new = if fields.get("field").is_some_and(|field| !field.is_nil()) {
        let new = rebuild(&error, ErrorKind::InvalidAttribute, fields, &["field", "required?"]);
        // The message always shows a value then.
        if new.get("value").is_none() { new.value(Value::Nil) } else { new }
    } else if fields.get("fields").is_some_and(|f| f.as_list().is_some_and(|f| !f.is_empty())) {
        rebuild(&error, ErrorKind::InvalidChanges, fields, &["fields"])
    } else {
        return AshError::from(message);
    };
    new.message(message)
}
