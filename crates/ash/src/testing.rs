//! Helpers for tests (`Ash.Test`).

use crate::error::ErrorClass;
use crate::page::{Page, Results};
use crate::value::RecordState;
use crate::{
    ActionInput, AshError, BulkResult, Changeset, Keyword, Map, Query, Record, Result, Value,
};
use std::sync::Arc;

/// Something that can have errors: changesets, queries, action inputs and results.
pub trait HasErrors {
    /// The errors as a class error.
    fn errors(&self) -> Option<AshError>;
    /// What this is, for messages.
    fn describe(&self) -> &'static str {
        "value"
    }
}
impl HasErrors for Changeset {
    fn errors(&self) -> Option<AshError> {
        self.to_error()
    }
    fn describe(&self) -> &'static str {
        "changeset"
    }
}
impl HasErrors for Query {
    fn errors(&self) -> Option<AshError> {
        self.to_error()
    }
    fn describe(&self) -> &'static str {
        "query"
    }
}
impl HasErrors for ActionInput {
    fn errors(&self) -> Option<AshError> {
        self.to_error()
    }
    fn describe(&self) -> &'static str {
        "action input"
    }
}
impl HasErrors for AshError {
    fn errors(&self) -> Option<AshError> {
        Some(crate::error::to_error_class(self.clone()))
    }
}
impl<T> HasErrors for Result<T> {
    fn errors(&self) -> Option<AshError> {
        self.as_ref().err().and_then(HasErrors::errors)
    }
}
impl HasErrors for BulkResult {
    fn errors(&self) -> Option<AshError> {
        let errors = self.errors.clone().unwrap_or_default();
        (!errors.is_empty()).then(|| crate::error::to_error_class(errors))
    }
    fn describe(&self) -> &'static str {
        "bulk result"
    }
}
impl<T: HasErrors + ?Sized> HasErrors for &T {
    fn errors(&self) -> Option<AshError> {
        (*self).errors()
    }
    fn describe(&self) -> &'static str {
        (*self).describe()
    }
}

/// Panics unless there is an error that matches. Returns the first one that does.
///
/// ```
/// use ash::prelude::*;
/// use ash::testing::assert_has_error;
/// # resource! {
/// #     pub Post, domain: Blog, data_layer: Ets;
/// #     attributes {
/// #         uuid_primary_key :id
/// #         attribute :title, :string, public?: true, allow_nil?: false
/// #     }
/// #     actions { defaults [create: :*] }
/// # }
/// # domain! { pub Blog; resources { resource Post } }
///
/// # fn main() {
/// let changeset = Changeset::for_create(Post, "create", (), ());
/// let error = assert_has_error(&changeset, |error| error.get_field() == Some(atom!("title")));
/// assert_eq!(error.kind(), ErrorKind::Required);
/// # }
/// ```
#[track_caller]
pub fn assert_has_error(subject: impl HasErrors, matches: impl Fn(&AshError) -> bool) -> AshError {
    assert_has_error_of(subject, None, matches)
}
/// [`assert_has_error`] that also checks the class of the errors.
#[track_caller]
pub fn assert_has_error_of(
    subject: impl HasErrors,
    class: Option<ErrorClass>,
    matches: impl Fn(&AshError) -> bool,
) -> AshError {
    let what = subject.describe();
    let Some(error) = subject.errors() else {
        match class {
            Some(class) => {
                panic!(
                    "Expected the {what} to have errors of class {class:?}, but it had no errors"
                )
            }
            None => panic!(
                "Expected the {what} to have errors matching the provided callback, but it had no \
                 errors"
            ),
        }
    };
    if let Some(class) = class {
        assert!(
            error.class() == class,
            "Expected the {what} to have errors of class {class:?}, got: {:?}",
            error.class()
        );
    }
    match error.errors().iter().find(|error| matches(error)) {
        Some(error) => error.clone(),
        None => panic!(
            "Expected at least one error to match the provided callback, but none did.\n\n\
             Errors:\n\n{:#?}",
            error.errors()
        ),
    }
}
/// Panics when there is an error that matches.
#[track_caller]
pub fn refute_has_error(subject: impl HasErrors, matches: impl Fn(&AshError) -> bool) {
    let Some(error) = subject.errors() else { return };
    if let Some(matching) = error.errors().iter().find(|error| matches(error)) {
        panic!(
            "Expected no errors to match the provided callback, but one did.\n\nMatching Error:\
             \n\n{matching:#?}\n\nErrors:\n\n{:#?}",
            error.errors()
        );
    }
}

/// Removes metadata, so that data that was read in different ways can be compared.
pub trait StripMetadata {
    fn strip_metadata(self) -> Self;
}
impl StripMetadata for Record {
    fn strip_metadata(mut self) -> Self {
        self.metadata = Map::new();
        self.state = RecordState::default();
        for value in self.fields.values_mut() {
            *value = std::mem::take(value).strip_metadata();
        }
        self.calculations = self.calculations.strip_metadata();
        self.aggregates = self.aggregates.strip_metadata();
        self
    }
}
impl StripMetadata for Map {
    fn strip_metadata(self) -> Self {
        self.into_iter().map(|(key, value)| (key, value.strip_metadata())).collect()
    }
}
impl StripMetadata for Value {
    fn strip_metadata(self) -> Self {
        match self {
            Value::Record(record) => Value::from(Arc::unwrap_or_clone(record).strip_metadata()),
            Value::List(items) => Value::list(Arc::unwrap_or_clone(items).strip_metadata()),
            Value::Tuple(items) => Value::tuple(Arc::unwrap_or_clone(items).strip_metadata()),
            Value::Map(map) => Value::from(Arc::unwrap_or_clone(map).strip_metadata()),
            Value::Keyword(keyword) => Value::from(
                Arc::unwrap_or_clone(keyword)
                    .into_iter()
                    .map(|(name, value)| (name, value.strip_metadata()))
                    .collect::<Keyword>(),
            ),
            Value::Struct(value) => {
                let mut value = Arc::unwrap_or_clone(value);
                for field in value.fields.values_mut() {
                    *field = std::mem::take(field).strip_metadata();
                }
                Value::from(value)
            }
            Value::Union(union) => {
                let mut union = Arc::unwrap_or_clone(union);
                union.value = union.value.strip_metadata();
                Value::from(union)
            }
            Value::Opaque(opaque) => match opaque.downcast_ref::<Page>() {
                Some(page) => Value::opaque(page.clone().strip_metadata()),
                None => Value::Opaque(opaque),
            },
            other => other,
        }
    }
}
impl StripMetadata for Page {
    fn strip_metadata(mut self) -> Self {
        self.results = self.results.strip_metadata();
        self
    }
}
impl StripMetadata for Results {
    fn strip_metadata(self) -> Self {
        match self {
            Results::List(records) => Results::List(records.strip_metadata()),
            Results::Page(page) => Results::Page(Box::new(page.strip_metadata())),
        }
    }
}
impl<T: StripMetadata> StripMetadata for Vec<T> {
    fn strip_metadata(self) -> Self {
        self.into_iter().map(StripMetadata::strip_metadata).collect()
    }
}
impl<T: StripMetadata> StripMetadata for Option<T> {
    fn strip_metadata(self) -> Self {
        self.map(StripMetadata::strip_metadata)
    }
}
impl<T: StripMetadata, E> StripMetadata for std::result::Result<T, E> {
    fn strip_metadata(self) -> Self {
        self.map(StripMetadata::strip_metadata)
    }
}
/// A copy without metadata.
pub fn strip_metadata<T: StripMetadata + Clone>(value: &T) -> T {
    value.clone().strip_metadata()
}
/// `assert_eq!` that ignores metadata, such as how records were read.
#[macro_export]
macro_rules! assert_stripped_eq {
    ($left:expr, $right:expr $(, $($message:tt)+)?) => {
        ::std::assert_eq!(
            $crate::testing::strip_metadata(&$left),
            $crate::testing::strip_metadata(&$right)
            $(, $($message)+)?
        )
    };
}
/// `assert_ne!` that ignores metadata.
#[macro_export]
macro_rules! assert_stripped_ne {
    ($left:expr, $right:expr $(, $($message:tt)+)?) => {
        ::std::assert_ne!(
            $crate::testing::strip_metadata(&$left),
            $crate::testing::strip_metadata(&$right)
            $(, $($message)+)?
        )
    };
}
/// Asserts that a list contains a record, ignoring metadata.
#[macro_export]
macro_rules! assert_stripped_in {
    ($item:expr, $list:expr) => {{
        let (item, list) =
            ($crate::testing::strip_metadata(&$item), $crate::testing::strip_metadata(&$list));
        ::std::assert!(list.contains(&item), "{item:?} is not in {list:?}");
    }};
}
/// Asserts that a list does not contain a record, ignoring metadata.
#[macro_export]
macro_rules! assert_stripped_not_in {
    ($item:expr, $list:expr) => {{
        let (item, list) =
            ($crate::testing::strip_metadata(&$item), $crate::testing::strip_metadata(&$list));
        ::std::assert!(!list.contains(&item), "{item:?} is in {list:?}");
    }};
}
