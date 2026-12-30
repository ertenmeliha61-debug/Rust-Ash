use super::super::{SubjectKind, Validation};
use super::support::*;
use crate::error::to_error_class;
use crate::gettext::error_message;
use crate::resource::change::AtomicValidation;
use crate::resource::options::Options;
use crate::types::Atomic;
use crate::{AshError, Atom, Context, ErrorKind, Expr, Keyword, Result, SubjectRef, atom};

/// See [`super::present`], [`super::absent`], [`super::attributes_present`] and
/// [`super::attributes_absent`].
#[derive(Clone, Debug)]
pub struct Present {
    pub attributes: Vec<Atom>,
    pub at_least: Option<usize>,
    pub at_most: Option<usize>,
    pub exactly: Option<usize>,
    /// Ignore arguments with the same names.
    pub attributes_only: bool,
}
impl Present {
    pub(super) fn from_options(
        attributes: Vec<Atom>,
        opts: Keyword,
        attributes_only: bool,
    ) -> Result<Self> {
        if opts.is_empty() {
            let exactly = Some(attributes.len());
            return Ok(Present {
                attributes,
                at_least: None,
                at_most: None,
                exactly,
                attributes_only,
            });
        }
        let opts = Options::new(opts, &["at_least", "at_most", "exactly"])?;
        Ok(Present {
            attributes,
            at_least: opts.non_neg_integer("at_least")?,
            at_most: opts.non_neg_integer("at_most")?,
            exactly: opts.non_neg_integer("exactly")?,
            attributes_only,
        })
    }
    /// The same requirement, but for how many are missing.
    pub(super) fn absent(
        attributes: Vec<Atom>,
        opts: Keyword,
        attributes_only: bool,
    ) -> Result<Self> {
        let none =
            Present { attributes, at_least: None, at_most: None, exactly: None, attributes_only };
        if opts.is_empty() {
            return Ok(Present { exactly: Some(0), ..none });
        }
        let opts = Options::new(opts, &["at_least", "at_most", "exactly"])?;
        let count = none.attributes.len();
        let rest = |absent: usize| count.saturating_sub(absent);
        if let Some(exactly) = opts.non_neg_integer("exactly")? {
            return Ok(Present { exactly: Some(rest(exactly)), ..none });
        }
        let (at_least, at_most) =
            (opts.non_neg_integer("at_least")?, opts.non_neg_integer("at_most")?);
        Ok(Present {
            at_most: at_least.map(rest).or(at_most.is_none().then_some(0)),
            at_least: Some(at_most.map_or(0, rest)),
            ..none
        })
    }
    fn is_present(&self, subject: SubjectRef<'_>, name: Atom) -> bool {
        match subject {
            SubjectRef::Changeset(changeset) if self.attributes_only => {
                changeset.is_attribute_present(name)
            }
            SubjectRef::Changeset(changeset) => changeset.is_present(name),
            subject => !subject.get_argument(name).is_nil(),
        }
    }
    fn message(&self) -> &'static str {
        let single = self.attributes.len() == 1;
        if self.exactly == Some(0) {
            error_message("must be absent")
        } else if single && self.at_most.is_some() {
            error_message("must not be present")
        } else if single {
            error_message("must be present")
        } else if self.exactly.is_some() {
            error_message("exactly %{exactly} of %{keys} must be present")
        } else if self.at_least.is_some() {
            error_message("at least %{at_least} of %{keys} must be present")
        } else {
            error_message("at most %{at_most} of %{keys} must be present")
        }
    }
    fn vars(&self) -> Keyword {
        let mut vars = Keyword::new().with("keys", join_names(&self.attributes, ","));
        let limits =
            [("at_least", self.at_least), ("at_most", self.at_most), ("exactly", self.exactly)];
        for (name, value) in limits {
            if let Some(value) = value {
                vars.put(name, value);
            }
        }
        vars
    }
}
impl Validation for Present {
    fn name(&self) -> Atom {
        if self.attributes_only {
            atom!("Ash.Resource.Validation.AttributesPresent")
        } else {
            atom!("Ash.Resource.Validation.Present")
        }
    }
    fn opts(&self) -> Keyword {
        let mut opts = self.vars();
        opts.delete("keys");
        opts.with("attributes", self.attributes.clone())
    }
    fn supports(&self) -> Vec<SubjectKind> {
        if self.attributes_only { vec![SubjectKind::Changeset] } else { ANY_SUBJECT.to_vec() }
    }
    fn validate(&self, subject: SubjectRef<'_>, _context: &Context) -> Result<()> {
        let is_present = |name: &&Atom| self.is_present(subject, **name);
        let present = self.attributes.iter().filter(is_present).count();
        let missing_or_extra = match (self.exactly, self.at_least, self.at_most) {
            (Some(exactly), _, _) if present != exactly => Some(present < exactly),
            (_, Some(at_least), _) if present < at_least => Some(true),
            (_, _, Some(at_most)) if present > at_most => Some(false),
            _ => None,
        };
        let Some(missing) = missing_or_extra else {
            return Ok(());
        };
        let message = self.message();
        let names = crate::Value::list(self.attributes.iter().copied());
        let vars = self.vars().with("attributes", names.clone()).with("fields", names);
        match self.attributes.as_slice() {
            [name] if self.exactly != Some(0) => Err(AshError::invalid_attribute(*name, message)
                .value(subject.get_attribute(*name))
                // Lets a changeset ignore this for a value that was given, but could not be cast.
                .with("required?", missing)
                .vars(&vars)),
            names => Err(AshError::invalid_changes(names, message).vars(&vars)),
        }
    }
    fn atomic(
        &self,
        subject: SubjectRef<'_>,
        context: &Context,
    ) -> Result<Atomic<Vec<AtomicValidation>>> {
        let Some(first) = self.attributes.first().copied() else {
            return Ok(Atomic::Atomic(vec![]));
        };
        let value_of = |name: &Atom| {
            if !self.attributes_only && is_argument(subject, *name) {
                Expr::value(subject.get_argument(*name))
            } else {
                Expr::atomic_ref(*name)
            }
        };
        let values: Vec<Expr> = self.attributes.iter().map(value_of).collect();
        let count = values.len();
        let nils = Expr::call("count_nils", vec![Expr::List(values.clone())]);
        // Negative when more values are asked for than there are, so that the check always fails.
        let allowed_nils = |present: usize| count as i64 - present as i64;
        let check = |failed: Expr, message: &str, limit: (&'static str, usize)| {
            let keys = join_names(&self.attributes, ", ");
            let check = AtomicCheck {
                field: first,
                failed,
                value: values[0].clone(),
                message: message.into(),
                vars: vec![(limit.0, limit.1.into()), ("keys", keys.into())],
            };
            let fields = Some(self.attributes.clone());
            AtomicValidation { fields, ..check.build(context) }
        };
        let mut checks = vec![];
        if let Some(exactly) = self.exactly {
            let failed = match (count, exactly) {
                (1, 0) => is_nil(values[0].clone()).not(),
                (1, _) => is_nil(values[0].clone()),
                _ => Expr::op("!=", nils.clone(), allowed_nils(exactly)),
            };
            checks.push(check(failed, self.message(), ("exactly", exactly)));
        }
        if let Some(at_least) = self.at_least {
            let failed = Expr::op(">", nils.clone(), allowed_nils(at_least));
            let message = error_message("at least %{at_least} of %{keys} must be present");
            checks.push(check(failed, message, ("at_least", at_least)));
        }
        if let Some(at_most) = self.at_most {
            let failed = Expr::op("<", nils, allowed_nils(at_most));
            let message = error_message("at most %{at_most} of %{keys} must be present");
            checks.push(check(failed, message, ("at_most", at_most)));
        }
        Ok(Atomic::Atomic(checks))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn describe(&self) -> (String, Keyword) {
        (self.message().into(), self.vars())
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

/// See [`super::required`].
pub struct Required {
    pub attributes: Vec<Atom>,
}
const IS_REQUIRED: &str = error_message("is required");
impl Validation for Required {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Validation.Required")
    }
    fn opts(&self) -> Keyword {
        Keyword::new().with("attributes", self.attributes.clone())
    }
    fn supports(&self) -> Vec<SubjectKind> {
        ANY_SUBJECT.to_vec()
    }
    fn validate(&self, subject: SubjectRef<'_>, _context: &Context) -> Result<()> {
        let is_missing = |name: &&Atom| match subject {
            SubjectRef::Changeset(changeset) => !changeset.is_present(**name),
            subject => subject.get_argument(**name).is_nil(),
        };
        let mut errors: Vec<AshError> = self
            .attributes
            .iter()
            .filter(is_missing)
            .map(|name| {
                AshError::invalid_attribute(*name, IS_REQUIRED)
                    .value(subject.get_attribute(*name))
                    .with("required?", true)
            })
            .collect();
        match errors.len() {
            0 => Ok(()),
            1 => Err(errors.remove(0)),
            _ => Err(to_error_class(errors)),
        }
    }
    fn atomic(
        &self,
        subject: SubjectRef<'_>,
        context: &Context,
    ) -> Result<Atomic<Vec<AtomicValidation>>> {
        let message = context.message.as_deref().unwrap_or(IS_REQUIRED);
        let check = |name: &Atom| {
            let value = if is_argument(subject, *name) {
                Expr::value(subject.get_argument(*name))
            } else {
                Expr::atomic_ref(*name)
            };
            let fields = vec![
                (Atom::new("field").into(), (*name).into()),
                (Atom::new("value").into(), value.clone()),
                (Atom::new("message").into(), message.into()),
                (Atom::new("required?").into(), true.into()),
            ];
            AtomicValidation {
                fields: Some(vec![*name]),
                condition: is_nil(value),
                error: error(ErrorKind::InvalidAttribute, Expr::Map(fields)),
            }
        };
        Ok(Atomic::Atomic(self.attributes.iter().map(check).collect()))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn describe(&self) -> (String, Keyword) {
        (IS_REQUIRED.into(), Keyword::new())
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}
