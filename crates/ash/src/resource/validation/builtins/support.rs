//! What the built in validations share.

use super::super::SubjectKind;
use crate::changeset::redact;
use crate::resource::change::AtomicValidation;
use crate::types::Atomic;
use crate::{AshError, Atom, Context, ErrorKind, Expr, Keyword, Result, SubjectRef, Value};

pub const ANY_SUBJECT: [SubjectKind; 3] =
    [SubjectKind::Changeset, SubjectKind::Query, SubjectKind::ActionInput];

/// Whether the values of a field are left out of errors.
pub fn should_redact(subject: SubjectRef<'_>, field: Atom) -> bool {
    crate::config::get().redact_sensitive_values_in_errors
        && (subject.action().and_then(|a| a.argument(field)).is_some_and(|a| a.sensitive)
            || subject.resource().attribute(field).is_some_and(|a| a.sensitive))
}
pub fn maybe_redact(subject: SubjectRef<'_>, field: Atom, value: Value) -> Value {
    if should_redact(subject, field) { redact(value) } else { value }
}

pub fn is_argument(subject: SubjectRef<'_>, name: Atom) -> bool {
    subject.action().is_some_and(|action| action.argument(name).is_some())
}
/// The value of an argument, or of an attribute of a changeset. `None` when an argument was not
/// given, and for attributes of other subjects.
pub fn argument_or_attribute(subject: SubjectRef<'_>, name: Atom) -> Option<Value> {
    if is_argument(subject, name) {
        subject.fetch_argument(name)
    } else {
        subject.as_changeset().map(|changeset| changeset.get_attribute(name))
    }
}

/// Why an atomic update can not run a validation in memory: it needs the value of an attribute that
/// is not changing, and the original data is not known.
pub fn unknown_value(subject: SubjectRef<'_>, name: Atom, validation: &str) -> Option<String> {
    let changeset = subject.as_changeset()?;
    let is_known =
        changeset.data_record().is_some() || changeset.fetch_argument_or_change(name).is_some();
    (!is_known).then(|| {
        format!(
            "can't atomically run {validation} validation on attribute `{name}` that is not changing"
        )
    })
}

/// The text of a value that can be converted to a string.
pub fn to_text(value: &Value) -> Option<String> {
    match value {
        Value::Str(_)
        | Value::CiString(_)
        | Value::Atom(_)
        | Value::Bool(_)
        | Value::Int(_)
        | Value::Float(_)
        | Value::Decimal(_)
        | Value::Date(_)
        | Value::Time(_)
        | Value::NaiveDateTime(_)
        | Value::DateTime(_)
        | Value::Duration(_) => Some(value.to_string()),
        Value::Binary(bytes) => String::from_utf8(bytes.to_vec()).ok(),
        _ => None,
    }
}
/// Values separated by commas, for messages.
pub fn join(values: &[Value]) -> String {
    values.iter().map(Value::to_string).collect::<Vec<_>>().join(", ")
}
pub fn join_names(names: &[Atom], separator: &str) -> String {
    names.iter().map(Atom::as_str).collect::<Vec<_>>().join(separator)
}

/// `InvalidAttribute` or `InvalidArgument` for a field with a value.
pub fn error_for(
    kind: ErrorKind,
    subject: SubjectRef<'_>,
    field: Atom,
    value: Value,
    message: &str,
    vars: Keyword,
) -> AshError {
    AshError::new(kind)
        .field(field)
        .value(maybe_redact(subject, field, value))
        .message(message)
        .vars(&vars)
}

/// The atomic form of validations that already know their result.
pub fn known(result: Result<()>) -> Result<Atomic<Vec<AtomicValidation>>> {
    result.map(|()| Atomic::Atomic(vec![]))
}
pub fn is_nil(expr: Expr) -> Expr {
    Expr::call("is_nil", vec![expr])
}
/// The value to show in errors that the data layer raises.
pub fn atomic_error_value(subject: SubjectRef<'_>, field: Atom) -> Expr {
    if should_redact(subject, field) {
        Expr::value(redact(Value::Nil))
    } else {
        Expr::atomic_ref(field)
    }
}
/// An atomic validation that fails with an `InvalidAttribute` error when `failed` is true.
pub struct AtomicCheck {
    pub field: Atom,
    pub failed: Expr,
    pub value: Expr,
    pub message: String,
    pub vars: Vec<(&'static str, Expr)>,
}
impl AtomicCheck {
    /// Uses the message of the validation in the definition, if there is one.
    pub fn build(self, context: &Context) -> AtomicValidation {
        let message = context.message.clone().unwrap_or(self.message);
        let vars = self.vars.into_iter().map(|(name, value)| (Atom::new(name).into(), value));
        let fields = vec![
            (Atom::new("field").into(), self.field.into()),
            (Atom::new("value").into(), self.value),
            (Atom::new("message").into(), message.into()),
            (Atom::new("vars").into(), Expr::Map(vars.collect())),
        ];
        AtomicValidation {
            fields: Some(vec![self.field]),
            condition: self.failed,
            error: error(ErrorKind::InvalidAttribute, Expr::Map(fields)),
        }
    }
}
/// `error(kind, fields)`
pub fn error(kind: ErrorKind, fields: Expr) -> Expr {
    Expr::call("error", vec![Atom::new(kind.name()).into(), fields])
}
