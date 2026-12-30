use super::super::{SubjectKind, Validation, run, run_atomic};
use super::support::*;
use crate::resource::change::AtomicValidation;
use crate::types::Atomic;
use crate::{
    AshError, Atom, Context, ErrorKind, Expr, Keyword, Map, Result, SubjectRef, Value, atom,
};
use std::sync::Arc;

type Validations = [Arc<dyn Validation>];

/// Composed validations use the descriptions of their parts.
fn check_descriptions(validations: &Validations, name: Atom) -> Result<()> {
    for validation in validations {
        validation.init()?;
        if validation.describe().0.is_empty() {
            return Err(AshError::framework(format!(
                "{} must implement `describe/1` function to be used in {name}",
                validation.name()
            )));
        }
    }
    Ok(())
}
fn describe_all(validations: &Validations) -> String {
    validations.iter().map(|v| v.describe().0).collect::<Vec<_>>().join(", ")
}
/// The subjects that every validation supports.
fn common_subjects(validations: &Validations) -> Vec<SubjectKind> {
    let Some((first, rest)) = validations.split_first() else {
        return vec![];
    };
    let mut supported = first.supports();
    supported.retain(|kind| rest.iter().all(|validation| validation.supports().contains(kind)));
    supported
}
fn error_with(message: String, vars: &Keyword) -> AshError {
    AshError::new(ErrorKind::InvalidAttribute).message(message).vars(vars)
}
/// `error(InvalidChanges, %{fields: .., message: .., vars: ..})`, with the message of the
/// definition, if there is one.
fn atomic_error(
    fields: &[Atom],
    context: &Context,
    describe: impl FnOnce() -> (String, Keyword),
) -> Expr {
    let (message, vars) = match &context.message {
        Some(message) => (message.clone(), Keyword::new()),
        None => describe(),
    };
    let fields =
        Map::new().with("fields", fields).with("message", message).with("vars", Map::from(vars));
    error(ErrorKind::InvalidChanges, fields.into())
}
/// Merges the atomic validations of a single validation: it fails when any of them does. `None`
/// when it is known to pass. Later ones come first, which matters for conditions that are `nil`: in
/// memory, `nil or false` is `false`, but `false or nil` is `nil`.
fn merge(validations: Vec<AtomicValidation>) -> Option<(Vec<Atom>, Expr)> {
    let fields = all_fields(&validations);
    let failed = validations.into_iter().map(|validation| validation.condition);
    Some((fields, failed.reduce(|failed, condition| condition.or(failed))?))
}
fn all_fields(validations: &[AtomicValidation]) -> Vec<Atom> {
    let mut fields = vec![];
    for field in validations.iter().flat_map(|v| v.fields.iter().flatten()) {
        if !fields.contains(field) {
            fields.push(*field);
        }
    }
    fields
}

/// See [`super::all`].
pub struct All {
    pub validations: Vec<Arc<dyn Validation>>,
}
impl Validation for All {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Validation.All")
    }
    fn opts(&self) -> Keyword {
        names(&self.validations)
    }
    fn init(&self) -> Result<()> {
        check_descriptions(&self.validations, self.name())
    }
    fn supports(&self) -> Vec<SubjectKind> {
        common_subjects(&self.validations)
    }
    fn validate(&self, subject: SubjectRef<'_>, context: &Context) -> Result<()> {
        let passed = |v: &Arc<dyn Validation>| run(&**v, subject, context).is_ok();
        if self.validations.iter().all(passed) {
            return Ok(());
        }
        let (message, vars) = self.describe();
        Err(error_with(message, &vars))
    }
    fn atomic(
        &self,
        subject: SubjectRef<'_>,
        context: &Context,
    ) -> Result<Atomic<Vec<AtomicValidation>>> {
        let mut all = vec![];
        for validation in &self.validations {
            match run_atomic(&**validation, subject, context)? {
                Atomic::Atomic(validations) => all.extend(validations),
                Atomic::NotAtomic(reason) => return Ok(Atomic::NotAtomic(reason)),
            }
        }
        let Some((fields, condition)) = merge(all) else {
            return Ok(Atomic::Atomic(vec![]));
        };
        let error = atomic_error(&fields, context, || self.describe());
        Ok(Atomic::Atomic(vec![AtomicValidation { fields: Some(fields), condition, error }]))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn describe(&self) -> (String, Keyword) {
        (format!("must pass all of: {}", describe_all(&self.validations)), Keyword::new())
    }
    fn temporal_safe(&self) -> bool {
        self.validations.iter().all(|validation| validation.temporal_safe())
    }
    fn nested(&self) -> Vec<Arc<dyn Validation>> {
        self.validations.clone()
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}
fn names(validations: &Validations) -> Keyword {
    let names = validations.iter().map(|v| Value::tuple([v.name().into(), Value::from(v.opts())]));
    Keyword::new().with("validations", Value::list(names))
}

/// See [`super::any`].
pub struct Any {
    pub validations: Vec<Arc<dyn Validation>>,
}
impl Validation for Any {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Validation.Any")
    }
    fn opts(&self) -> Keyword {
        names(&self.validations)
    }
    fn init(&self) -> Result<()> {
        check_descriptions(&self.validations, self.name())
    }
    fn supports(&self) -> Vec<SubjectKind> {
        common_subjects(&self.validations)
    }
    fn validate(&self, subject: SubjectRef<'_>, context: &Context) -> Result<()> {
        let passed = |v: &Arc<dyn Validation>| run(&**v, subject, context).is_ok();
        if self.validations.iter().any(passed) {
            return Ok(());
        }
        let (message, vars) = self.describe();
        Err(error_with(message, &vars))
    }
    fn atomic(
        &self,
        subject: SubjectRef<'_>,
        context: &Context,
    ) -> Result<Atomic<Vec<AtomicValidation>>> {
        let mut fields: Vec<Atom> = vec![];
        let mut combined: Option<Expr> = None;
        for validation in &self.validations {
            let result = match run_atomic(&**validation, subject, context) {
                // It is known to fail, so it depends on the other ones.
                Err(_) => continue,
                Ok(Atomic::NotAtomic(reason)) => return Ok(Atomic::NotAtomic(reason)),
                Ok(Atomic::Atomic(validations)) => validations,
            };
            let Some((names, failed)) = merge(result) else {
                return Ok(Atomic::Atomic(vec![]));
            };
            fields.extend(
                names.into_iter().filter(|name| !fields.contains(name)).collect::<Vec<_>>(),
            );
            combined = Some(match combined {
                Some(combined) => failed.and(combined),
                None => failed,
            });
        }
        let Some(condition) = combined else {
            let (message, vars) = match &context.message {
                Some(message) => (message.clone(), Keyword::new()),
                None => self.describe(),
            };
            return Err(AshError::invalid_changes(&fields, message).vars(&vars));
        };
        let error = atomic_error(&fields, context, || self.describe());
        Ok(Atomic::Atomic(vec![AtomicValidation { fields: Some(fields), condition, error }]))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn describe(&self) -> (String, Keyword) {
        let descriptions = describe_all(&self.validations);
        (format!("must pass at least one of: {descriptions}"), Keyword::new())
    }
    fn temporal_safe(&self) -> bool {
        self.validations.iter().all(|validation| validation.temporal_safe())
    }
    fn nested(&self) -> Vec<Arc<dyn Validation>> {
        self.validations.clone()
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

/// See [`super::negate`].
pub struct Negate {
    pub validation: Arc<dyn Validation>,
}
impl Validation for Negate {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Validation.Negate")
    }
    fn opts(&self) -> Keyword {
        let validation = [self.validation.name().into(), Value::from(self.validation.opts())];
        Keyword::new().with("validation", Value::tuple(validation))
    }
    fn init(&self) -> Result<()> {
        check_descriptions(std::slice::from_ref(&self.validation), self.name())
    }
    fn supports(&self) -> Vec<SubjectKind> {
        self.validation.supports()
    }
    fn validate(&self, subject: SubjectRef<'_>, context: &Context) -> Result<()> {
        if run(&*self.validation, subject, context).is_err() {
            return Ok(());
        }
        let (message, vars) = self.describe();
        Err(error_with(message, &vars))
    }
    fn atomic(
        &self,
        subject: SubjectRef<'_>,
        context: &Context,
    ) -> Result<Atomic<Vec<AtomicValidation>>> {
        let validations = match run_atomic(&*self.validation, subject, context) {
            Err(_) => return Ok(Atomic::Atomic(vec![])),
            Ok(Atomic::NotAtomic(reason)) => return Ok(Atomic::NotAtomic(reason)),
            Ok(Atomic::Atomic(validations)) => validations,
        };
        let Some((fields, failed)) = merge(validations) else {
            let (message, vars) = self.describe();
            return Err(error_with(message, &vars));
        };
        let error = atomic_error(&fields, context, || self.describe());
        let condition = failed.not();
        Ok(Atomic::Atomic(vec![AtomicValidation { fields: Some(fields), condition, error }]))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn describe(&self) -> (String, Keyword) {
        let (message, vars) = self.validation.describe();
        (format!("must not pass validation: {message}"), vars)
    }
    fn temporal_safe(&self) -> bool {
        self.validation.temporal_safe()
    }
    fn nested(&self) -> Vec<Arc<dyn Validation>> {
        vec![self.validation.clone()]
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}
