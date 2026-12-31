//! Validations.

pub mod builtins;

use super::change::AtomicValidation;
use crate::gettext::error_message;
use crate::subject::SubjectRef;
use crate::types::Atomic;
use crate::{AshError, Atom, Changeset, Context, ErrorKind, Keyword, Result};
use std::sync::Arc;

/// The kinds of subjects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SubjectKind {
    Changeset,
    Query,
    ActionInput,
}
impl SubjectKind {
    /// The name of the matching Elixir module, which messages use.
    pub fn as_str(&self) -> &'static str {
        match self {
            SubjectKind::Changeset => "Ash.Changeset",
            SubjectKind::Query => "Ash.Query",
            SubjectKind::ActionInput => "Ash.ActionInput",
        }
    }
}

/// Checks a changeset, query or action input. Options are the fields of the implementing struct.
///
/// Put [`#[callbacks]`](macro@crate::callbacks) on implementations that define `atomic` or
/// `batch_validate`, so that Ash knows about them.
#[allow(unused_variables)]
pub trait Validation: Send + Sync + 'static {
    fn name(&self) -> Atom {
        Atom::new(std::any::type_name::<Self>())
    }
    /// The options, for introspection.
    fn opts(&self) -> Keyword {
        Keyword::new()
    }
    /// Validates the options when the resource is built.
    fn init(&self) -> Result<()> {
        Ok(())
    }
    /// What it does, for people, when that is more than its name and options say. See
    /// [`describe`](crate::describe).
    fn features(
        &self,
        resource: crate::Resource,
        action: &crate::Action,
    ) -> Vec<crate::describe::Feature> {
        vec![]
    }
    /// The subjects this validation can be used with.
    fn supports(&self) -> Vec<SubjectKind> {
        vec![SubjectKind::Changeset]
    }
    fn validate(&self, subject: SubjectRef<'_>, context: &Context) -> Result<()>;
    fn has_validate(&self) -> bool {
        true
    }
    /// The atomic version of the validation.
    fn atomic(
        &self,
        subject: SubjectRef<'_>,
        context: &Context,
    ) -> Result<Atomic<Vec<AtomicValidation>>> {
        Ok(Atomic::NotAtomic(format!("{} does not implement `atomic`", self.name())))
    }
    fn is_atomic(&self) -> bool {
        false
    }
    /// Validates a whole batch at once, by adding errors. Used in bulk actions when
    /// `has_batch_validate` is true.
    fn batch_validate(&self, changesets: Vec<Changeset>, context: &Context) -> Vec<Changeset> {
        changesets
            .into_iter()
            .map(|changeset| match self.validate(SubjectRef::Changeset(&changeset), context) {
                Ok(()) => changeset,
                Err(error) => changeset.add_error(error),
            })
            .collect()
    }
    fn has_batch_validate(&self) -> bool {
        false
    }
    /// Whether `batch_validate` is used for these changesets, instead of validating them one by one.
    fn batch_callbacks(&self, changesets: &[Changeset], context: &Context) -> bool {
        true
    }
    /// The message and its variables, for documentation and for messages of composed validations.
    fn describe(&self) -> (String, Keyword) {
        (String::new(), Keyword::new())
    }
    fn temporal_safe(&self) -> bool {
        false
    }
    /// The validations that this one is made of, for `any`, `all` and `negate`.
    fn nested(&self) -> Vec<Arc<dyn Validation>> {
        vec![]
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        None
    }
}

/// Conversion into a validation: any [`Validation`], a function, or an expression.
pub trait IntoValidation {
    fn into_validation(self) -> Arc<dyn Validation>;
}
impl<T: Validation> IntoValidation for T {
    fn into_validation(self) -> Arc<dyn Validation> {
        Arc::new(self)
    }
}
impl IntoValidation for Arc<dyn Validation> {
    fn into_validation(self) -> Arc<dyn Validation> {
        self
    }
}

/// Fails when the validation can not be used here: with this kind of subject, or because it did not
/// declare that it works on temporal resources.
pub(crate) fn assert_usable(validation: &dyn Validation, subject: SubjectRef<'_>) -> Result<()> {
    let kind = subject.kind();
    if kind != SubjectKind::Changeset && !validation.supports().contains(&kind) {
        return Err(AshError::new(ErrorKind::UnsupportedSubject)
            .with("subject", Atom::new(kind.as_str()))
            .with("module", validation.name()));
    }
    crate::temporal::assert_temporal_safe(
        "validation",
        validation.name(),
        || validation.temporal_safe(),
        subject.resource(),
        subject.action(),
    )
}
pub(crate) fn run(
    validation: &dyn Validation,
    subject: SubjectRef<'_>,
    context: &Context,
) -> Result<()> {
    assert_usable(validation, subject)?;
    validation.validate(subject, context)
}
/// Whether a validation used as a condition passes.
pub(crate) fn holds(
    validation: &dyn Validation,
    subject: SubjectRef<'_>,
    context: &Context,
) -> Result<bool> {
    assert_usable(validation, subject)?;
    Ok(validation.validate(subject, context).is_ok())
}
/// Applies the atomic implementation of a validation.
pub(crate) fn run_atomic(
    validation: &dyn Validation,
    subject: SubjectRef<'_>,
    context: &Context,
) -> Result<Atomic<Vec<AtomicValidation>>> {
    assert_usable(validation, subject)?;
    validation.atomic(subject, context)
}

/// The validation made from an inline function. Create one with [`validation_fn`].
pub struct FunctionValidation<F>(pub F);
impl<F> Validation for FunctionValidation<F>
where
    F: Fn(SubjectRef<'_>, &Context) -> Result<()> + Send + Sync + 'static,
{
    fn name(&self) -> Atom {
        Atom::new("Ash.Resource.Validation.Function")
    }
    fn supports(&self) -> Vec<SubjectKind> {
        vec![SubjectKind::Changeset, SubjectKind::Query, SubjectKind::ActionInput]
    }
    fn validate(&self, subject: SubjectRef<'_>, context: &Context) -> Result<()> {
        (self.0)(subject, context)
    }
    fn describe(&self) -> (String, Keyword) {
        let function = std::any::type_name::<F>();
        (
            error_message("must pass function %{function}").into(),
            Keyword::new().with("function", function),
        )
    }
}
/// Makes a validation from a function.
pub fn validation_fn<F>(f: F) -> Arc<dyn Validation>
where
    F: Fn(SubjectRef<'_>, &Context) -> Result<()> + Send + Sync + 'static,
{
    Arc::new(FunctionValidation(f))
}
