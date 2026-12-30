use super::{AshError, ErrorClass, ErrorInput, ErrorKind};
use crate::{Subject, Value};
use indexmap::IndexMap;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

/// Anything that can be turned into a list of errors.
pub trait IntoErrors {
    fn into_errors(self) -> Vec<AshError>;
}
impl IntoErrors for AshError {
    fn into_errors(self) -> Vec<AshError> {
        vec![self]
    }
}
impl<T: Into<AshError>> IntoErrors for Vec<T> {
    fn into_errors(self) -> Vec<AshError> {
        self.into_iter().map(Into::into).collect()
    }
}
impl IntoErrors for &str {
    fn into_errors(self) -> Vec<AshError> {
        vec![AshError::unknown(self)]
    }
}
impl IntoErrors for String {
    fn into_errors(self) -> Vec<AshError> {
        vec![AshError::unknown(self)]
    }
}
impl IntoErrors for super::TypeError {
    fn into_errors(self) -> Vec<AshError> {
        vec![self.into()]
    }
}

/// What an error handler returns: the error to use in place of the original one, several of them, or
/// none to ignore it.
pub trait HandledErrors {
    fn into_handled(self) -> Vec<AshError>;
}
impl HandledErrors for AshError {
    fn into_handled(self) -> Vec<AshError> {
        vec![self]
    }
}
impl HandledErrors for Option<AshError> {
    fn into_handled(self) -> Vec<AshError> {
        self.into_iter().collect()
    }
}
impl HandledErrors for Vec<AshError> {
    fn into_handled(self) -> Vec<AshError> {
        self
    }
}

/// Groups errors under the most severe class among them (`Ash.Error.to_error_class/2`). Nested
/// class errors are flattened. A single class error stays the same one.
pub fn to_error_class(errors: impl IntoErrors) -> AshError {
    let mut errors = errors.into_errors();
    if errors.is_empty() {
        // Something failed, although an error handler ignored all errors, for example.
        errors.push(AshError::unknown("unknown error: []"));
    }
    if let [error] = &errors[..]
        && let Some(special) = special(error)
    {
        return special.clone();
    }
    let mut error =
        if errors.len() == 1 && errors[0].is_class() { errors.remove(0) } else { build(errors) };
    if error.errors().len() > 1 {
        let data = error.data_mut();
        data.errors = remove_required_if_other_errors_exist(std::mem::take(&mut data.errors));
    }
    error
}
/// The error itself when it is of the class [`ErrorClass::Special`], also as the only one of its class.
fn special(error: &AshError) -> Option<&AshError> {
    let error = match error.errors() {
        [single] => single,
        _ => error,
    };
    (error.class() == ErrorClass::Special).then_some(error)
}
/// A single error stays as it is, several become a class that has all of them
/// (`Ash.Error.to_ash_error/3`).
pub(crate) fn to_ash_error(mut errors: Vec<AshError>) -> AshError {
    if errors.len() == 1 { errors.remove(0) } else { build(errors) }
}

/// [`to_error_class`] for what an action returns. From now on a plain message is an unknown error,
/// also when the error is added to the changeset of another action.
pub(crate) fn to_returned_error(error: AshError) -> AshError {
    let is_message = |error: &AshError| error.input_kind() == Some(ErrorInput::Message);
    let mut error = to_error_class(error);
    if error.data().errors.iter().any(is_message) {
        for error in error.data_mut().errors.iter_mut().filter(|error| is_message(error)) {
            error.data_mut().source = None;
        }
    }
    error
}

/// The error itself, but a plain message is an unknown error from now on.
pub(crate) fn without_input_kind(mut error: AshError) -> AshError {
    if error.input_kind() == Some(ErrorInput::Message) {
        error.data_mut().source = None;
    }
    error
}

/// [`to_error_class`], remembering the subject that the errors belong to.
pub fn to_error_class_for(errors: impl IntoErrors, subject: Subject) -> AshError {
    let mut error = to_error_class(errors);
    error.data_mut().subject = Some(Arc::new(subject));
    error
}

fn flatten(error: AshError, out: &mut Vec<AshError>) {
    // The class of an error without details is all there is to know.
    if error.is_class() && !error.errors().is_empty() {
        error.data().errors.iter().cloned().for_each(|e| flatten(e, out));
    } else {
        out.push(error);
    }
}

fn build(errors: Vec<AshError>) -> AshError {
    let mut flat = vec![];
    errors.into_iter().for_each(|e| flatten(e, &mut flat));
    let flat = dedup(flat);
    let class = flat.iter().map(|e| e.class()).min().unwrap_or(ErrorClass::Unknown);
    let class = class.min(ErrorClass::Unknown);
    let mut error = AshError::new(ErrorKind::Class);
    let data = error.data_mut();
    data.class = class;
    data.errors = flat;
    error
}

/// Removes repeated errors, keeping the first one.
fn dedup(errors: Vec<AshError>) -> Vec<AshError> {
    let mut seen: HashMap<u64, Vec<usize>> = HashMap::new();
    let mut out: Vec<AshError> = Vec::with_capacity(errors.len());
    for error in errors {
        let mut hasher = DefaultHasher::new();
        hash(&error, &mut hasher);
        let candidates = seen.entry(hasher.finish()).or_default();
        let is_repeated = candidates.iter().any(|index| {
            out[*index] == error && out[*index].data().bread_crumbs == error.data().bread_crumbs
        });
        if !is_repeated {
            candidates.push(out.len());
            out.push(error);
        }
    }
    out
}
fn hash(error: &AshError, state: &mut DefaultHasher) {
    let data = error.data();
    (data.kind, &data.fields, &data.path, &data.bread_crumbs).hash(state);
}

/// "is required" is noise when the same field already has a more specific error. When it is only said
/// several times, the one with the most breadcrumbs stays, as the first error.
fn remove_required_if_other_errors_exist(errors: Vec<AshError>) -> Vec<AshError> {
    let is_required =
        |e: &AshError| matches!(e.kind(), ErrorKind::Required | ErrorKind::QueryRequired);
    if !errors.iter().any(is_required) {
        return errors;
    }
    type Place = (Vec<Value>, Value);
    let mut explained: HashSet<Place> = HashSet::new();
    let mut required: IndexMap<Place, Vec<AshError>> = IndexMap::new();
    for error in &errors {
        let place = |field: &Value| (error.path().to_vec(), field.clone());
        let field = error.get("field").filter(|field| !field.is_nil());
        if !is_required(error) {
            let fields = error.get("fields").cloned().unwrap_or_default().wrap_list();
            explained.extend(fields.iter().chain(field).map(place));
        } else if let Some(field) = field {
            required.entry(place(field)).or_default().push(error.clone());
        }
    }
    let is_noise = |error: &AshError| {
        let Some(field) = error.get("field").filter(|_| is_required(error)) else { return false };
        let place = (error.path().to_vec(), field.clone());
        explained.contains(&place) || required.get(&place).is_some_and(|errors| errors.len() > 1)
    };
    let mut kept: Vec<AshError> = errors.iter().filter(|error| !is_noise(error)).cloned().collect();
    let repeated = required
        .into_iter()
        .filter(|(place, errors)| errors.len() > 1 && !explained.contains(place));
    for (_, errors) in repeated {
        let crumbs = |error: &AshError| error.data().bread_crumbs.len();
        let most = errors.iter().map(crumbs).max().unwrap_or_default();
        kept.splice(0..0, errors.into_iter().find(|error| crumbs(error) == most));
    }
    kept
}
