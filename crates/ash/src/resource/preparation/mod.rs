//! Preparations: reusable modifications of queries and action inputs.

pub mod builtins;

use super::validation::SubjectKind;
use crate::{ActionInput, AshError, Atom, Context, ErrorKind, Keyword, Query, Result, SubjectRef};
use std::sync::Arc;

/// Modifies a query, or the input of a generic action. Options are the fields of the implementing
/// struct.
#[allow(unused_variables)]
pub trait Preparation: Send + Sync + 'static {
    fn name(&self) -> Atom {
        Atom::new(std::any::type_name::<Self>())
    }
    fn opts(&self) -> Keyword {
        Keyword::new()
    }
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
    fn supports(&self) -> Vec<SubjectKind> {
        vec![SubjectKind::Query]
    }
    fn prepare(&self, query: Query, context: &Context) -> Query {
        query
    }
    fn prepare_input(&self, input: ActionInput, context: &Context) -> ActionInput {
        input
    }
    fn temporal_safe(&self) -> bool {
        false
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        None
    }
}

/// Conversion into a preparation.
pub trait IntoPreparation {
    fn into_preparation(self) -> Arc<dyn Preparation>;
}
impl<T: Preparation> IntoPreparation for T {
    fn into_preparation(self) -> Arc<dyn Preparation> {
        Arc::new(self)
    }
}
impl IntoPreparation for Arc<dyn Preparation> {
    fn into_preparation(self) -> Arc<dyn Preparation> {
        self
    }
}

/// Fails when the preparation can not be used here: with this kind of subject, or because it did not
/// declare that it works on temporal resources.
pub(crate) fn assert_usable(preparation: &dyn Preparation, subject: SubjectRef<'_>) -> Result<()> {
    let kind = subject.kind();
    if !preparation.supports().contains(&kind) {
        return Err(AshError::new(ErrorKind::UnsupportedSubject)
            .with("subject", Atom::new(kind.as_str()))
            .with("module", preparation.name()));
    }
    crate::temporal::assert_temporal_safe(
        "preparation",
        preparation.name(),
        || preparation.temporal_safe(),
        subject.resource(),
        subject.action(),
    )
}

/// The preparation made from an inline function. Create one with [`preparation_fn`].
pub struct FunctionPreparation<F>(pub F);
impl<F> Preparation for FunctionPreparation<F>
where
    F: Fn(Query, &Context) -> Query + Send + Sync + 'static,
{
    fn name(&self) -> Atom {
        Atom::new("Ash.Resource.Preparation.Function")
    }
    fn prepare(&self, query: Query, context: &Context) -> Query {
        (self.0)(query, context)
    }
}
/// Makes a preparation for read actions from a function.
pub fn preparation_fn<F>(f: F) -> Arc<dyn Preparation>
where
    F: Fn(Query, &Context) -> Query + Send + Sync + 'static,
{
    Arc::new(FunctionPreparation(f))
}
/// The preparation made from an inline function on action inputs.
pub struct FunctionInputPreparation<F>(pub F);
impl<F> Preparation for FunctionInputPreparation<F>
where
    F: Fn(ActionInput, &Context) -> ActionInput + Send + Sync + 'static,
{
    fn name(&self) -> Atom {
        Atom::new("Ash.Resource.Preparation.Function")
    }
    fn supports(&self) -> Vec<SubjectKind> {
        vec![SubjectKind::ActionInput]
    }
    fn prepare_input(&self, input: ActionInput, context: &Context) -> ActionInput {
        (self.0)(input, context)
    }
}
/// Makes a preparation for generic actions from a function.
pub fn input_preparation_fn<F>(f: F) -> Arc<dyn Preparation>
where
    F: Fn(ActionInput, &Context) -> ActionInput + Send + Sync + 'static,
{
    Arc::new(FunctionInputPreparation(f))
}
