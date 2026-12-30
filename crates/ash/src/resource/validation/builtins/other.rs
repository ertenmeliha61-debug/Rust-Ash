use super::super::{SubjectKind, Validation};
use super::support::*;
use crate::gettext::error_message;
use crate::resource::change::AtomicValidation;
use crate::types::Atomic;
use crate::{AshError, Atom, Context, Expr, Keyword, Result, SubjectRef, atom};

/// See [`super::action_is`].
pub struct ActionIs {
    pub actions: Vec<Atom>,
}
impl Validation for ActionIs {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Validation.ActionIs")
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("action", self.actions.clone())
    }
    fn supports(&self) -> Vec<SubjectKind> {
        ANY_SUBJECT.to_vec()
    }
    fn validate(&self, subject: SubjectRef<'_>, _context: &Context) -> Result<()> {
        if subject.action().is_some_and(|action| self.actions.contains(&action.name)) {
            return Ok(());
        }
        // This is meant for conditions, and says nothing about the input.
        let (message, vars) = self.describe();
        Err(AshError::unknown(message).vars(&vars))
    }
    fn atomic(
        &self,
        subject: SubjectRef<'_>,
        context: &Context,
    ) -> Result<Atomic<Vec<AtomicValidation>>> {
        known(self.validate(subject, context))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn describe(&self) -> (String, Keyword) {
        let vars = Keyword::new().with("action", join_names(&self.actions, ", "));
        (error_message("action must be one of %{action}").into(), vars)
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

/// See [`super::pre_flight_authorization`].
pub struct PreFlightAuthorization;
impl Validation for PreFlightAuthorization {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Validation.PreFlightAuthorization")
    }
    fn supports(&self) -> Vec<SubjectKind> {
        ANY_SUBJECT.to_vec()
    }
    fn validate(&self, subject: SubjectRef<'_>, _context: &Context) -> Result<()> {
        if subject.private().pre_flight_authorization {
            return Ok(());
        }
        Err(AshError::unknown("action is not being run in a pre-flight authorization context"))
    }
    fn atomic(
        &self,
        subject: SubjectRef<'_>,
        context: &Context,
    ) -> Result<Atomic<Vec<AtomicValidation>>> {
        known(self.validate(subject, context))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn describe(&self) -> (String, Keyword) {
        (error_message("must be in a pre-flight authorization context").into(), Keyword::new())
    }
    fn temporal_safe(&self) -> bool {
        true
    }
}

/// See [`super::expression`].
pub struct Expression {
    pub condition: Expr,
    pub error: Expr,
}
impl Validation for Expression {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Validation.Expression")
    }
    fn opts(&self) -> Keyword {
        Keyword::new()
            .with("condition", self.condition.clone())
            .with("error_expr", self.error.clone())
    }
    /// Expressions are only evaluated as part of the action.
    fn has_validate(&self) -> bool {
        false
    }
    fn validate(&self, _subject: SubjectRef<'_>, _context: &Context) -> Result<()> {
        Ok(())
    }
    fn atomic(
        &self,
        _subject: SubjectRef<'_>,
        _context: &Context,
    ) -> Result<Atomic<Vec<AtomicValidation>>> {
        Ok(Atomic::Atomic(vec![AtomicValidation {
            fields: None,
            condition: self.condition.clone(),
            error: self.error.clone(),
        }]))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}
