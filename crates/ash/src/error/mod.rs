//! Errors.
//!
//! Every error is an [`AshError`]: a [`ErrorKind`] plus named fields, a path into the input and
//! breadcrumbs. Actions return *class* errors ([`ErrorKind::Class`]) that group everything that
//! went wrong under the most severe [`ErrorClass`]: forbidden, then invalid, framework, unknown.

mod class;
mod kind;
mod message;
mod similar;

pub use class::{HandledErrors, IntoErrors, to_error_class, to_error_class_for};
pub(crate) use class::{to_ash_error, to_returned_error, without_input_kind};
pub use kind::ErrorKind;
pub(crate) use message::interpolate;
pub(crate) use similar::jaro_distance;

use crate::gettext::error_message;
use crate::{Atom, Keyword, Resource, Value, atom};
use std::fmt;
use std::sync::Arc;

const NO_VARS: [&str; 3] = ["field", "message", "path"];

/// The result of everything that can fail with an [`AshError`].
pub type Result<T, E = AshError> = std::result::Result<T, E>;

/// Error classes, most severe first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ErrorClass {
    /// The actor is not allowed to do it.
    Forbidden,
    /// The input is wrong.
    Invalid,
    /// Ash was used in a wrong way.
    Framework,
    /// Anything else, such as errors of a database or other crates.
    Unknown,
    /// A message from a hook to the caller of the action. An action that fails with nothing else
    /// returns it as it is, without grouping it under a class.
    Special,
}
impl ErrorClass {
    pub fn as_str(&self) -> &'static str {
        match self {
            ErrorClass::Forbidden => "forbidden",
            ErrorClass::Invalid => "invalid",
            ErrorClass::Framework => "framework",
            ErrorClass::Unknown => "unknown",
            ErrorClass::Special => "special",
        }
    }
    /// The first line of a report.
    pub fn header(&self) -> &'static str {
        match self {
            ErrorClass::Forbidden => "Forbidden Error",
            ErrorClass::Invalid => "Invalid Error",
            ErrorClass::Framework => "Framework Error",
            ErrorClass::Unknown => "Unknown Error",
            ErrorClass::Special => "Special Error",
        }
    }
}

/// An error raised by Ash or by user code running inside of an action. Cheap to clone.
#[derive(Clone)]
pub struct AshError(Arc<ErrorData>);

/// Everything an [`AshError`] knows.
#[derive(Clone)]
pub struct ErrorData {
    pub kind: ErrorKind,
    pub class: ErrorClass,
    /// The named fields of the error, for example `field`, `message`, `value` or `resource`.
    pub fields: Keyword,
    /// Interpolation variables for `message` (`%{min}` style).
    pub vars: Keyword,
    /// Where in the input the error happened. Segments are atoms, strings and integers.
    pub path: Vec<Value>,
    /// What was going on when the error happened, from the outside to the inside.
    pub bread_crumbs: Vec<String>,
    /// The errors grouped by a class error.
    pub errors: Vec<AshError>,
    /// The subject that a class error was created for, without its errors. See [`AshError::subject`].
    pub subject: Option<Arc<crate::Subject>>,
    /// Arbitrary extra data, such as the policy breakdown of a forbidden error, or the original
    /// Rust error of an unknown error.
    pub source: Option<Arc<dyn std::any::Any + Send + Sync>>,
}

impl AshError {
    pub fn new(kind: ErrorKind) -> Self {
        AshError(Arc::new(ErrorData {
            kind,
            class: kind.class(),
            fields: Keyword::new(),
            vars: Keyword::new(),
            path: vec![],
            bread_crumbs: vec![],
            errors: vec![],
            subject: None,
            source: None,
        }))
    }
    /// An error of class unknown with a message.
    pub fn unknown(message: impl Into<String>) -> Self {
        AshError::new(ErrorKind::UnknownError).message(message)
    }
    /// A framework error: something was used incorrectly.
    pub fn framework(message: impl Into<String>) -> Self {
        AshError::new(ErrorKind::InvalidUsage).message(message)
    }
    /// Somebody asks too often. APIs answer with 429, and say after how many seconds to try again.
    pub fn too_many_requests(retry_after: u64) -> Self {
        let error = AshError::new(ErrorKind::TOO_MANY_REQUESTS).with("retry_after", retry_after);
        error.message("too many requests, try again later")
    }
    /// Something that is needed does not work right now, such as another system. APIs answer with 503. The
    /// reason is only for the log.
    pub fn unavailable(reason: impl Into<String>) -> Self {
        AshError::new(ErrorKind::UNAVAILABLE).message(reason)
    }
    /// Wraps any Rust error, which [`AshError::source_as`] gives back. This is also how to use errors
    /// of your own: implement [`std::error::Error`] for them, and choose the class that they belong
    /// to with [`AshError::with_class`], which is unknown otherwise.
    ///
    /// ```
    /// use ash::prelude::*;
    ///
    /// /// A user who is too young was about to be created.
    /// #[derive(Debug)]
    /// struct TooYoung {
    ///     age: i64,
    /// }
    /// impl std::fmt::Display for TooYoung {
    ///     fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    ///         write!(f, "Must be 21 or older, got: {}.", self.age)
    ///     }
    /// }
    /// impl std::error::Error for TooYoung {}
    /// impl From<TooYoung> for AshError {
    ///     fn from(error: TooYoung) -> Self {
    ///         AshError::from_std(error).with_class(ErrorClass::Invalid)
    ///     }
    /// }
    ///
    /// let error = ash::error::to_error_class(AshError::from(TooYoung { age: 20 }));
    /// assert_eq!(error.class(), ErrorClass::Invalid);
    /// assert_eq!(error.find_source::<TooYoung>().unwrap().age, 20);
    /// ```
    pub fn from_std(error: impl std::error::Error + Send + Sync + 'static) -> Self {
        let message = error.to_string();
        AshError::unknown(message).source(error)
    }
    /// `Ash.Error.Changes.InvalidAttribute`
    pub fn invalid_attribute(field: impl Into<Atom>, message: impl Into<String>) -> Self {
        AshError::new(ErrorKind::InvalidAttribute).field(field).message(message)
    }
    /// `Ash.Error.Changes.InvalidArgument`
    pub fn invalid_argument(field: impl Into<Atom>, message: impl Into<String>) -> Self {
        AshError::new(ErrorKind::InvalidArgument).field(field).message(message)
    }
    /// `Ash.Error.Changes.InvalidChanges`
    pub fn invalid_changes(fields: &[Atom], message: impl Into<String>) -> Self {
        AshError::new(ErrorKind::InvalidChanges).with("fields", fields).message(message)
    }
    /// `Ash.Error.Changes.Required`. `kind` is `attribute`, `argument` or `relationship`.
    pub fn required(field: impl Into<Atom>, kind: &str) -> Self {
        AshError::new(ErrorKind::Required).field(field).with("type", Atom::new(kind))
    }

    /// A problem in the definition of a resource or domain (Spark's `DslError`). `path` leads to
    /// the entity or option in the DSL, for example `["attributes", "title"]`.
    pub fn dsl(module: impl Into<Atom>, path: &[&str], message: impl Into<String>) -> Self {
        let path: Vec<Atom> = path.iter().map(|p| Atom::new(p)).collect();
        AshError::new(ErrorKind::InvalidDsl)
            .with("module", module.into())
            .with("path", path)
            .message(message)
    }

    pub fn data(&self) -> &ErrorData {
        &self.0
    }
    pub fn data_mut(&mut self) -> &mut ErrorData {
        Arc::make_mut(&mut self.0)
    }
    pub fn kind(&self) -> ErrorKind {
        self.0.kind
    }
    pub fn class(&self) -> ErrorClass {
        self.0.class
    }
    pub fn path(&self) -> &[Value] {
        &self.0.path
    }
    /// The grouped errors of a class error; empty for a plain error.
    pub fn errors(&self) -> &[AshError] {
        &self.0.errors
    }
    /// Whether this groups other errors.
    pub fn is_class(&self) -> bool {
        self.0.kind == ErrorKind::Class
    }
    /// Whether this error, or any error grouped by it, is of `kind`.
    pub fn has_kind(&self, kind: ErrorKind) -> bool {
        self.find(kind).is_some()
    }
    /// Finds the first error of `kind`, searching grouped errors depth first.
    pub fn find(&self, kind: ErrorKind) -> Option<&AshError> {
        if self.0.kind == kind {
            return Some(self);
        }
        self.0.errors.iter().find_map(|e| e.find(kind))
    }
    /// Every leaf error: the error itself, or the flattened errors of a class error.
    pub fn leaves(&self) -> Vec<&AshError> {
        if self.is_class() {
            self.0.errors.iter().flat_map(|e| e.leaves()).collect()
        } else {
            vec![self]
        }
    }

    /// A named field of the error.
    pub fn get(&self, name: impl Into<Atom>) -> Option<&Value> {
        self.0.fields.get(name)
    }
    /// The `field` the error is about.
    pub fn get_field(&self) -> Option<Atom> {
        self.get("field").and_then(Value::as_atom)
    }
    /// The raw `message` option, before interpolation. See [`AshError::message_text`].
    pub fn get_message(&self) -> Option<&str> {
        self.get("message").and_then(Value::as_str)
    }

    /// Sets a named field. Builder style, like the other setters.
    pub fn with(mut self, name: impl Into<Atom>, value: impl Into<Value>) -> Self {
        self.data_mut().fields.put(name, value);
        self
    }
    /// Sets the field that the error is about.
    pub fn field(self, field: impl Into<Atom>) -> Self {
        self.with("field", field.into())
    }
    /// Sets the message, which can contain variables: `must be at least %{min}`.
    pub fn message(self, message: impl Into<String>) -> Self {
        self.with("message", message.into())
    }
    /// Sets the value that is wrong.
    pub fn value(self, value: impl Into<Value>) -> Self {
        self.with("value", value)
    }
    /// Sets the resource that the error is about.
    pub fn resource(self, resource: Resource) -> Self {
        self.with("resource", resource)
    }
    /// Sets a variable of the message. `field`, `message` and `path` are properties of the error,
    /// and never variables.
    pub fn var(mut self, name: impl Into<Atom>, value: impl Into<Value>) -> Self {
        let name = name.into();
        if !NO_VARS.contains(&name.as_str()) {
            self.data_mut().vars.put(name, value);
        }
        self
    }
    /// Sets variables of the message, like [`AshError::var`].
    pub fn vars(mut self, vars: &Keyword) -> Self {
        let data = self.data_mut();
        data.vars = std::mem::take(&mut data.vars).merge(&vars.drop_keys(&NO_VARS));
        self
    }
    /// Prepends `path` to the path of the error, and of the errors it groups.
    pub fn at_path(mut self, path: &[Value]) -> Self {
        if path.is_empty() {
            return self;
        }
        let data = self.data_mut();
        data.path.splice(0..0, path.iter().cloned());
        data.errors =
            std::mem::take(&mut data.errors).into_iter().map(|e| e.at_path(path)).collect();
        self
    }
    /// The changeset, query or action input that a class error was created for, with the errors of
    /// the class as its errors. An action that fails returns such an error.
    pub fn subject(&self) -> Option<crate::Subject> {
        let mut subject = crate::Subject::clone(self.0.subject.as_deref()?);
        let errors = self.0.errors.clone();
        match &mut subject {
            crate::Subject::Changeset(subject) => subject.errors = errors,
            crate::Subject::Query(subject) => subject.errors = errors,
            crate::Subject::ActionInput(subject) => subject.errors = errors,
        }
        Some(subject)
    }
    /// Adds what was going on when the error happened.
    pub fn bread_crumb(mut self, crumb: impl Into<String>) -> Self {
        let crumb = crumb.into();
        let data = self.data_mut();
        data.errors = std::mem::take(&mut data.errors)
            .into_iter()
            .map(|e| e.bread_crumb(crumb.clone()))
            .collect();
        data.bread_crumbs.insert(0, crumb);
        self
    }
    /// Changes the class, which depends on the kind otherwise.
    pub fn with_class(mut self, class: ErrorClass) -> Self {
        self.data_mut().class = class;
        self
    }
    /// Attaches extra data.
    pub fn source(mut self, source: impl std::any::Any + Send + Sync) -> Self {
        self.data_mut().source = Some(Arc::new(source));
        self
    }
    /// The extra data attached with [`AshError::source`].
    pub fn source_as<T: 'static>(&self) -> Option<&T> {
        self.0.source.as_ref().and_then(|s| s.downcast_ref())
    }
    /// The first [`AshError::source_as`] of this error or the ones it groups, such as an error of
    /// your own.
    pub fn find_source<T: 'static>(&self) -> Option<&T> {
        self.source_as().or_else(|| self.errors().iter().find_map(|e| e.find_source()))
    }

    /// The full name of the error, for example `Ash.Error.Changes.Required`, or `Ash.Error.Invalid`
    /// for class errors.
    pub fn name(&self) -> &'static str {
        match (self.kind(), self.class()) {
            (ErrorKind::Class, ErrorClass::Forbidden) => "Ash.Error.Forbidden",
            (ErrorKind::Class, ErrorClass::Invalid) => "Ash.Error.Invalid",
            (ErrorKind::Class, ErrorClass::Framework) => "Ash.Error.Framework",
            (ErrorKind::Class, ErrorClass::Unknown) => "Ash.Error.Unknown",
            (kind, _) => kind.name(),
        }
    }
    /// The error, or the errors it groups, as a list by class, in words that suit the user of an
    /// application.
    pub fn descriptions(&self) -> String {
        message::descriptions(self)
    }
    /// The message of this single error, with variables interpolated and without breadcrumbs.
    pub fn message_text(&self) -> String {
        message::message(self)
    }
}

/// Class errors print the full report that Ash prints: a header, and every error with its path and
/// breadcrumbs. Other errors print their message.
impl fmt::Display for AshError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&message::full_message(self))
    }
}
impl fmt::Debug for AshError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        message::debug(self, f)
    }
}
impl std::error::Error for AshError {}
/// Errors are equal when their kind, fields, vars, path and grouped errors are.
impl PartialEq for AshError {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
            || (self.0.kind == other.0.kind
                && self.0.fields == other.0.fields
                && self.0.vars == other.0.vars
                && self.0.path == other.0.path
                && self.0.errors == other.0.errors)
    }
}
/// Marks errors that were made from a plain message or a keyword list. Changesets, queries and
/// action inputs turn them into the kind that fits when they are added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ErrorInput {
    Message,
    Keyword,
}
impl AshError {
    /// Whether this error still has to be turned into a specific kind.
    pub(crate) fn input_kind(&self) -> Option<ErrorInput> {
        self.source_as::<ErrorInput>().copied()
    }
}
impl From<&str> for AshError {
    fn from(value: &str) -> Self {
        AshError::unknown(value).source(ErrorInput::Message)
    }
}
macro_rules! from_std {
    ($($t:ty),* $(,)?) => {$(
        impl From<$t> for AshError {
            fn from(value: $t) -> Self {
                AshError::from_std(value)
            }
        }
    )*};
}
from_std!(
    serde_json::Error,
    std::io::Error,
    std::fmt::Error,
    std::num::ParseIntError,
    std::num::ParseFloatError,
    std::str::Utf8Error,
    std::string::FromUtf8Error,
);
impl From<String> for AshError {
    fn from(value: String) -> Self {
        AshError::unknown(value).source(ErrorInput::Message)
    }
}
/// `field` or `fields`, `message`, `value`, `path`, and variables for the message. Names of fields
/// can be strings.
impl From<Keyword> for AshError {
    fn from(mut value: Keyword) -> Self {
        for key in ["field", "fields"] {
            if let Some(names) = value.get(key) {
                let names = to_names(names);
                value.put(key, names);
            }
        }
        let mut error = AshError::new(ErrorKind::UnknownError).source(ErrorInput::Keyword);
        let data = error.data_mut();
        data.path = value.fetch("path").wrap_list();
        data.vars = value.clone();
        data.fields = value.drop_keys(&["path"]);
        error
    }
}

/// The names of fields as atoms, also when they were given as text.
pub(crate) fn to_names(names: &Value) -> Value {
    match names {
        Value::Str(name) => Atom::new(name).into(),
        Value::List(names) => Value::list(names.iter().map(to_names)),
        other => other.clone(),
    }
}

/// The error of a type callback. Types do not know which field they are used for, so they return
/// details that Ash turns into full errors with [`crate::types::errors_for_field`].
#[derive(Clone, Debug, PartialEq)]
pub enum TypeError {
    /// `:error`, reported as "is invalid".
    Invalid,
    /// One or more messages with variables.
    Details(Vec<ErrorDetail>),
    /// Complete errors, for example from casting an embedded resource.
    Errors(Vec<AshError>),
    /// Both kinds, in order: a composite type can have members that fail in different ways.
    Mixed(Vec<std::result::Result<ErrorDetail, AshError>>),
}
/// A message with interpolation variables. The vars `field`, `fields`, `path`, `index` and `value`
/// have a special meaning: they become the matching parts of the resulting error.
#[derive(Clone, Debug, PartialEq)]
pub struct ErrorDetail {
    pub message: String,
    pub vars: Keyword,
}
impl TypeError {
    pub fn message(message: impl Into<String>) -> Self {
        TypeError::Details(vec![ErrorDetail { message: message.into(), vars: Keyword::new() }])
    }
    pub fn detail(message: impl Into<String>, vars: Keyword) -> Self {
        TypeError::Details(vec![ErrorDetail { message: message.into(), vars }])
    }
    /// The individual errors. `Invalid` becomes the detail "is invalid".
    pub fn into_details(self) -> Vec<std::result::Result<ErrorDetail, AshError>> {
        match self {
            TypeError::Invalid => {
                vec![Ok(ErrorDetail {
                    message: error_message("is invalid").into(),
                    vars: Keyword::new(),
                })]
            }
            TypeError::Details(details) => details.into_iter().map(Ok).collect(),
            TypeError::Errors(errors) => errors.into_iter().map(Err).collect(),
            TypeError::Mixed(errors) => errors,
        }
    }
    /// The opposite of [`TypeError::into_details`].
    pub fn from_details(details: Vec<std::result::Result<ErrorDetail, AshError>>) -> Self {
        if details.iter().all(|d| d.is_ok()) {
            TypeError::Details(details.into_iter().filter_map(|d| d.ok()).collect())
        } else if details.iter().all(|d| d.is_err()) {
            TypeError::Errors(details.into_iter().filter_map(|d| d.err()).collect())
        } else {
            TypeError::Mixed(details)
        }
    }
    /// Adds a variable to every detail that does not have it yet.
    pub fn with_var(mut self, name: &str, value: impl Into<Value>) -> Self {
        let value = value.into();
        if self == TypeError::Invalid {
            self = TypeError::message(error_message("is invalid"));
        }
        match &mut self {
            TypeError::Details(details) => details.iter_mut().for_each(|d| {
                d.vars.put_new(name, value.clone());
            }),
            TypeError::Mixed(details) => details.iter_mut().flatten().for_each(|d| {
                d.vars.put_new(name, value.clone());
            }),
            _ => {}
        }
        self
    }
}
impl From<&str> for TypeError {
    fn from(value: &str) -> Self {
        TypeError::message(value)
    }
}
impl From<String> for TypeError {
    fn from(value: String) -> Self {
        TypeError::message(value)
    }
}
impl From<AshError> for TypeError {
    fn from(value: AshError) -> Self {
        TypeError::Errors(vec![value])
    }
}
impl From<TypeError> for AshError {
    fn from(value: TypeError) -> Self {
        let mut errors: Vec<AshError> = value
            .into_details()
            .into_iter()
            .map(|d| match d {
                Ok(ErrorDetail { message, vars }) => {
                    let mut error = AshError::new(ErrorKind::InvalidAttribute).message(message);
                    if let Some(field) = vars.get(atom!("field")) {
                        error = error.with(atom!("field"), field.clone());
                    }
                    let path = vars.fetch(atom!("path")).wrap_list();
                    let index = vars.get(atom!("index")).cloned();
                    let path: Vec<Value> = index.into_iter().chain(path).collect();
                    error.vars(&vars).at_path(&path)
                }
                Err(error) => error,
            })
            .collect();
        if errors.len() == 1 { errors.remove(0) } else { to_error_class(errors) }
    }
}
