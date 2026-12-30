use super::super::{SubjectKind, Validation};
use super::support::*;
use crate::gettext::error_message;
use crate::resource::change::AtomicValidation;
use crate::types::Atomic;
use crate::{Atom, Context, ErrorKind, Expr, Keyword, Result, SubjectRef, Value, atom, comparable};

/// See [`super::one_of`].
pub struct OneOf {
    pub attribute: Atom,
    pub values: Expr,
}
const ONE_OF: &str = error_message("expected one of %{values}");
impl Validation for OneOf {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Validation.OneOf")
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("attribute", self.attribute).with("values", self.values.clone())
    }
    fn supports(&self) -> Vec<SubjectKind> {
        ANY_SUBJECT.to_vec()
    }
    fn validate(&self, subject: SubjectRef<'_>, _context: &Context) -> Result<()> {
        let values = subject.fill_value(&self.values)?.wrap_list();
        match argument_or_attribute(subject, self.attribute) {
            None | Some(Value::Nil) => Ok(()),
            Some(value) if comparable::try_contains(&values, &value)? => Ok(()),
            Some(value) => {
                let vars = Keyword::new().with("values", join(&values));
                let kind = ErrorKind::InvalidAttribute;
                Err(error_for(kind, subject, self.attribute, value, ONE_OF, vars))
            }
        }
    }
    fn atomic(
        &self,
        subject: SubjectRef<'_>,
        context: &Context,
    ) -> Result<Atomic<Vec<AtomicValidation>>> {
        if is_argument(subject, self.attribute) {
            return known(self.validate(subject, context));
        }
        let values = subject.fill_value(&self.values)?.wrap_list();
        let current = Expr::atomic_ref(self.attribute);
        let text = join(&values);
        let check = AtomicCheck {
            field: self.attribute,
            failed: current.is_in(Value::list(values)).not(),
            value: atomic_error_value(subject, self.attribute),
            message: ONE_OF.into(),
            vars: vec![("values", text.into())],
        };
        Ok(Atomic::Atomic(vec![check.build(context)]))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn describe(&self) -> (String, Keyword) {
        (ONE_OF.into(), Keyword::new().with("values", describe_list(&self.values)))
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}
fn describe_list(values: &Expr) -> String {
    match values.to_value() {
        Some(values) => join(&values.wrap_list()),
        None => format!("{values:?}"),
    }
}

/// See [`super::data_one_of`].
pub struct DataOneOf {
    pub attribute: Atom,
    pub values: Expr,
}
impl Validation for DataOneOf {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Validation.DataOneOf")
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("attribute", self.attribute).with("values", self.values.clone())
    }
    fn validate(&self, subject: SubjectRef<'_>, _context: &Context) -> Result<()> {
        let Some(changeset) = subject.as_changeset() else { return Ok(()) };
        let values = subject.fill_value(&self.values)?.wrap_list();
        let value = changeset.get_data(self.attribute);
        if comparable::try_contains(&values, &value)? {
            return Ok(());
        }
        let vars = Keyword::new().with("values", join(&values));
        Err(error_for(ErrorKind::InvalidAttribute, subject, self.attribute, value, ONE_OF, vars))
    }
    fn atomic(
        &self,
        subject: SubjectRef<'_>,
        context: &Context,
    ) -> Result<Atomic<Vec<AtomicValidation>>> {
        let values = subject.fill_value(&self.values)?.wrap_list();
        let text = join(&values);
        let current = Expr::field(self.attribute);
        let (nils, values): (Vec<Value>, Vec<Value>) = values.into_iter().partition(Value::is_nil);
        let not_in = |values: Vec<Value>| current.clone().is_in(Value::list(values)).not();
        let failed = if nils.is_empty() {
            is_nil(current.clone()).or(not_in(values))
        } else if values.is_empty() {
            is_nil(current.clone()).not()
        } else {
            is_nil(current.clone()).not().and(not_in(values))
        };
        let value = if should_redact(subject, self.attribute) {
            atomic_error_value(subject, self.attribute)
        } else {
            current
        };
        let check = AtomicCheck {
            field: self.attribute,
            failed,
            value,
            message: ONE_OF.into(),
            vars: vec![("values", text.into())],
        };
        Ok(Atomic::Atomic(vec![check.build(context)]))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn describe(&self) -> (String, Keyword) {
        (ONE_OF.into(), Keyword::new().with("values", describe_list(&self.values)))
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

/// See [`super::attribute_equals`] and [`super::attribute_does_not_equal`].
pub struct AttributeEquals {
    pub attribute: Atom,
    pub value: Expr,
    /// Requires another value instead.
    pub negated: bool,
}
fn equality_message(negated: bool) -> &'static str {
    if negated {
        error_message("must not equal %{value}")
    } else {
        error_message("must equal %{value}")
    }
}
impl Validation for AttributeEquals {
    fn name(&self) -> Atom {
        if self.negated {
            atom!("Ash.Resource.Validation.AttributeDoesNotEqual")
        } else {
            atom!("Ash.Resource.Validation.AttributeEquals")
        }
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("attribute", self.attribute).with("value", self.value.clone())
    }
    fn validate(&self, subject: SubjectRef<'_>, _context: &Context) -> Result<()> {
        let Some(changeset) = subject.as_changeset() else { return Ok(()) };
        let expected = subject.fill_value(&self.value)?;
        let value = changeset.get_attribute(self.attribute);
        if comparable::try_equal(&value, &expected)? != self.negated {
            return Ok(());
        }
        let vars = Keyword::new().with("field", self.attribute).with("value", expected);
        let message = equality_message(self.negated);
        Err(error_for(ErrorKind::InvalidAttribute, subject, self.attribute, value, message, vars))
    }
    fn atomic(
        &self,
        subject: SubjectRef<'_>,
        context: &Context,
    ) -> Result<Atomic<Vec<AtomicValidation>>> {
        let expected = subject.fill_template(&self.value)?;
        let current = Expr::atomic_ref(self.attribute);
        let current_is_nil = is_nil(current.clone());
        let failed = match (self.negated, expected.is_nil()) {
            (true, true) => current_is_nil,
            (true, false) => current_is_nil.not().and(current.eq(expected.clone())),
            (false, true) => current_is_nil.not(),
            (false, false) => current_is_nil.or(Expr::op("!=", current, expected.clone())),
        };
        let check = AtomicCheck {
            field: self.attribute,
            failed,
            value: atomic_error_value(subject, self.attribute),
            message: equality_message(self.negated).into(),
            vars: vec![("field", self.attribute.into()), ("value", expected)],
        };
        Ok(Atomic::Atomic(vec![check.build(context)]))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn describe(&self) -> (String, Keyword) {
        let vars = Keyword::new().with("field", self.attribute).with("value", self.value.clone());
        (equality_message(self.negated).into(), vars)
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

/// See [`super::argument_equals`] and [`super::argument_does_not_equal`].
pub struct ArgumentEquals {
    pub argument: Atom,
    pub value: Expr,
    /// Requires another value instead.
    pub negated: bool,
}
impl Validation for ArgumentEquals {
    fn name(&self) -> Atom {
        if self.negated {
            atom!("Ash.Resource.Validation.ArgumentDoesNotEqual")
        } else {
            atom!("Ash.Resource.Validation.ArgumentEquals")
        }
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("argument", self.argument).with("value", self.value.clone())
    }
    fn supports(&self) -> Vec<SubjectKind> {
        ANY_SUBJECT.to_vec()
    }
    fn validate(&self, subject: SubjectRef<'_>, _context: &Context) -> Result<()> {
        let expected = subject.fill_value(&self.value)?;
        let value = subject.get_argument(self.argument);
        if value.loose_eq(&expected) != self.negated {
            return Ok(());
        }
        let vars = Keyword::new().with("field", self.argument).with("value", expected);
        let message = equality_message(self.negated);
        Err(error_for(ErrorKind::InvalidArgument, subject, self.argument, value, message, vars))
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
        let vars = Keyword::new().with("field", self.argument).with("value", self.value.clone());
        (equality_message(self.negated).into(), vars)
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

/// See [`super::argument_in`].
pub struct ArgumentIn {
    pub argument: Atom,
    pub list: Expr,
}
const ARGUMENT_IN: &str = error_message("must be in %{list}");
impl Validation for ArgumentIn {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Validation.ArgumentIn")
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("argument", self.argument).with("list", self.list.clone())
    }
    fn supports(&self) -> Vec<SubjectKind> {
        ANY_SUBJECT.to_vec()
    }
    fn validate(&self, subject: SubjectRef<'_>, _context: &Context) -> Result<()> {
        let list = subject.fill_value(&self.list)?;
        let value = subject.get_argument(self.argument);
        if list.as_list().is_some_and(|list| list.contains(&value)) {
            return Ok(());
        }
        let vars = Keyword::new().with("field", self.argument).with("list", list);
        let kind = ErrorKind::InvalidArgument;
        Err(error_for(kind, subject, self.argument, value, ARGUMENT_IN, vars))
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
        let vars = Keyword::new().with("field", self.argument).with("list", self.list.clone());
        (ARGUMENT_IN.into(), vars)
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}
