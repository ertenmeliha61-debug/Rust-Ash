use super::super::{SubjectKind, Validation};
use super::support::*;
use crate::changeset::redact;
use crate::gettext::error_message;
use crate::resource::ActionType;
use crate::resource::RelationshipType;
use crate::resource::change::AtomicValidation;
use crate::resource::options::Options;
use crate::types::Atomic;
use crate::{
    AshError, Atom, Changeset, Context, Expr, Keyword, Result, SubjectRef, Value, atom, comparable,
};

/// See [`super::changing`].
pub struct Changing {
    pub field: Atom,
    /// Also counts attributes that are set to the value they already have.
    pub touching: bool,
    pub to: Option<Expr>,
    pub from: Option<Expr>,
}
const MUST_BE_CHANGING: &str = error_message("must be changing");
impl Changing {
    pub(super) fn from_options(field: Atom, opts: Keyword) -> Result<Self> {
        let opts = Options::new(opts, &["touching?", "to", "from"])?;
        // `nil` is a value to compare with.
        let value = |name: &str| opts.keyword().get(name).map(Expr::value);
        let (to, from) = (value("to"), value("from"));
        Ok(Changing { field, touching: opts.bool("touching?", false)?, to, from })
    }
    fn error(&self, context: &Context) -> AshError {
        let message = context.message.as_deref().unwrap_or(MUST_BE_CHANGING);
        AshError::invalid_attribute(self.field, message)
    }
    fn is_changing(&self, changeset: &Changeset) -> Result<bool> {
        let Some(relationship) = changeset.resource.relationship(self.field) else {
            return self.attribute_changes(changeset, self.field);
        };
        if relationship.type_ == RelationshipType::BelongsTo {
            return Ok(self.attribute_changes(changeset, relationship.source_attribute())?
                || changeset.changing_relationship(self.field));
        }
        let compares = self.to.is_some() || self.from.is_some();
        Ok(!compares && changeset.changing_relationship(self.field))
    }
    fn attribute_changes(&self, changeset: &Changeset, name: Atom) -> Result<bool> {
        let touched = self.touching && changeset.casted_attributes.get_atom(name).is_some();
        if !touched && !changeset.changing_attribute(name) {
            return Ok(false);
        }
        if self.from.is_some() && changeset.action_type == ActionType::Create {
            return Ok(false);
        }
        let subject = SubjectRef::from(changeset);
        if let Some(from) = &self.from {
            let from = subject.fill_value(from)?;
            if !changeset.fetch_data(name).is_some_and(|value| value.loose_eq(&from)) {
                return Ok(false);
            }
        }
        if let Some(to) = &self.to {
            let to = subject.fill_value(to)?;
            let new = changeset
                .fetch_change(name)
                .or_else(|| changeset.casted_attributes.get_atom(name).cloned())
                .or_else(|| {
                    let atomic = changeset.atomics.iter().find(|(other, _)| *other == name);
                    atomic.map(|(_, value)| Value::expr(value.clone()))
                });
            if !new.is_some_and(|new| new.loose_eq(&to)) {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
impl Validation for Changing {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Validation.Changing")
    }
    fn opts(&self) -> Keyword {
        let mut opts = Keyword::new().with("field", self.field).with("touching?", self.touching);
        for (name, value) in [("to", &self.to), ("from", &self.from)] {
            if let Some(value) = value {
                opts.put(name, value.clone());
            }
        }
        opts
    }
    fn validate(&self, subject: SubjectRef<'_>, context: &Context) -> Result<()> {
        let Some(changeset) = subject.as_changeset() else { return Ok(()) };
        if self.is_changing(changeset)? { Ok(()) } else { Err(self.error(context)) }
    }
    fn atomic(
        &self,
        subject: SubjectRef<'_>,
        context: &Context,
    ) -> Result<Atomic<Vec<AtomicValidation>>> {
        let Some(changeset) = subject.as_changeset().filter(|_| !self.touching) else {
            return known(self.validate(subject, context));
        };
        if self.from.is_some() && changeset.action_type == ActionType::Create {
            return Err(self.error(context));
        }
        let field = match changeset.resource.relationship(self.field) {
            None => self.field,
            Some(relationship) if relationship.type_ == RelationshipType::BelongsTo => {
                relationship.source_attribute()
            }
            Some(_) => {
                return Ok(Atomic::NotAtomic(format!(
                    "can't atomically check if {} relationship is changing",
                    self.field
                )));
            }
        };
        if !changeset.changing_attribute(field) {
            return Err(self.error(context));
        }
        let (old, new) = (Expr::field(field), Expr::atomic_ref(field));
        let matches = |reference: &Expr, value: &Expr| -> Result<Expr> {
            let value = subject.fill_template(value)?;
            Ok(if value.is_nil() { is_nil(reference.clone()) } else { reference.clone().eq(value) })
        };
        let failed = match (&self.from, &self.to) {
            (Some(from), Some(to)) => matches(&old, from)?.and(matches(&new, to)?).not(),
            (Some(from), None) => matches(&old, from)?.not(),
            (None, Some(to)) => matches(&new, to)?.not(),
            (None, None) => {
                let old_is_nil = is_nil(old.clone());
                let both_nil = is_nil(new.clone()).and(old_is_nil.clone());
                both_nil.or(old_is_nil.not().and(new.eq(old)))
            }
        };
        let check = AtomicCheck {
            field,
            failed,
            value: atomic_error_value(subject, field),
            message: MUST_BE_CHANGING.into(),
            vars: vec![("field", field.into())],
        };
        Ok(Atomic::Atomic(vec![check.build(context)]))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn describe(&self) -> (String, Keyword) {
        (MUST_BE_CHANGING.into(), Keyword::new())
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

/// See [`super::confirm`].
pub struct Confirm {
    pub field: Atom,
    pub confirmation: Atom,
}
const DID_NOT_MATCH: &str = error_message("confirmation did not match value");
impl Confirm {
    fn should_redact(&self, subject: SubjectRef<'_>) -> bool {
        should_redact(subject, self.confirmation) || should_redact(subject, self.field)
    }
}
impl Validation for Confirm {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Validation.Confirm")
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("confirmation", self.confirmation).with("field", self.field)
    }
    fn supports(&self) -> Vec<SubjectKind> {
        ANY_SUBJECT.to_vec()
    }
    fn validate(&self, subject: SubjectRef<'_>, _context: &Context) -> Result<()> {
        let confirmation = subject.get_argument_or_attribute(self.confirmation);
        let value = subject.get_argument_or_attribute(self.field);
        if comparable::try_equal(&confirmation, &value)? {
            return Ok(());
        }
        let shown = if self.should_redact(subject) { redact(confirmation) } else { confirmation };
        Err(AshError::invalid_attribute(self.confirmation, DID_NOT_MATCH).value(shown))
    }
    fn atomic(
        &self,
        subject: SubjectRef<'_>,
        context: &Context,
    ) -> Result<Atomic<Vec<AtomicValidation>>> {
        let Some(changeset) = subject.as_changeset() else {
            return known(self.validate(subject, context));
        };
        let current = |name: Atom| match changeset.fetch_argument_or_change(name) {
            Some(value) => Expr::value(value),
            None => changeset.atomic_ref(name),
        };
        let confirmation = current(self.confirmation);
        let value = current(self.field);
        let failed = match (confirmation.is_nil(), value.is_nil()) {
            (true, true) => Expr::value(false),
            (true, false) => is_nil(value).not(),
            (false, true) => is_nil(confirmation.clone()).not(),
            (false, false) => {
                let one_is_nil =
                    Expr::op("!=", is_nil(confirmation.clone()), is_nil(value.clone()));
                let differ = Expr::op("!=", confirmation.clone(), value);
                one_is_nil.or(is_nil(confirmation.clone()).not().and(differ))
            }
        };
        let shown = if self.should_redact(subject) {
            Expr::value(redact(Value::Nil))
        } else {
            confirmation
        };
        let check = AtomicCheck {
            field: self.confirmation,
            failed,
            value: shown,
            message: DID_NOT_MATCH.into(),
            vars: vec![],
        };
        let fields = Some(vec![self.confirmation, self.field]);
        Ok(Atomic::Atomic(vec![AtomicValidation { fields, ..check.build(context) }]))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn describe(&self) -> (String, Keyword) {
        (DID_NOT_MATCH.into(), Keyword::new())
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}
