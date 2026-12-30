use super::super::{SubjectKind, Validation};
use super::support::*;
use crate::config::{self, LengthCount};
use crate::gettext::error_message;
use crate::resource::change::AtomicValidation;
use crate::resource::options::{Options, invalid};
use crate::types::Atomic;
use crate::types::builtin::string_length;
use crate::{AshError, Atom, Context, ErrorKind, Expr, Keyword, Result, SubjectRef, Value, atom};
use regex::Regex;

/// The text of a value, or an error that it has none.
fn text_of(subject: SubjectRef<'_>, field: Atom, value: &Value) -> Result<String> {
    to_text(value).ok_or_else(|| {
        let kind = ErrorKind::InvalidAttribute;
        let message = error_message("could not be parsed");
        error_for(kind, subject, field, value.clone(), message, Keyword::new())
    })
}

/// See [`super::matches`].
pub struct Match {
    pub attribute: Atom,
    pub regex: Regex,
}
impl Match {
    pub(super) fn new(attribute: Atom, regex: &str) -> Result<Self> {
        let regex = Regex::new(regex).map_err(AshError::from_std)?;
        Ok(Match { attribute, regex })
    }
    fn check(&self, subject: SubjectRef<'_>, value: Value) -> Result<()> {
        if value.is_nil() {
            return Ok(());
        }
        let text = to_text(&value);
        if text.as_ref().is_some_and(|text| self.regex.is_match(text)) {
            return Ok(());
        }
        let (message, vars) = self.describe();
        let value = text.map_or(value, Value::from);
        Err(error_for(ErrorKind::InvalidAttribute, subject, self.attribute, value, &message, vars))
    }
}
impl Validation for Match {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Validation.Match")
    }
    fn opts(&self) -> Keyword {
        Keyword::new()
            .with("attribute", self.attribute)
            .with("match", self.regex.clone())
            .with("message", self.describe().0)
    }
    fn supports(&self) -> Vec<SubjectKind> {
        ANY_SUBJECT.to_vec()
    }
    fn validate(&self, subject: SubjectRef<'_>, _context: &Context) -> Result<()> {
        match argument_or_attribute(subject, self.attribute) {
            Some(value) => self.check(subject, value),
            None => Ok(()),
        }
    }
    /// A regular expression can not be translated for a data layer, so only plain values work.
    fn atomic(
        &self,
        subject: SubjectRef<'_>,
        context: &Context,
    ) -> Result<Atomic<Vec<AtomicValidation>>> {
        let Some(changeset) =
            subject.as_changeset().filter(|_| !is_argument(subject, self.attribute))
        else {
            return known(self.validate(subject, context));
        };
        let atomic = changeset.atomics.iter().find(|(name, _)| *name == self.attribute);
        match atomic.map(|(_, value)| value.to_value()) {
            Some(Some(value)) => known(self.check(subject, value)),
            Some(None) => Ok(Atomic::NotAtomic("can't match on an atomic expression".into())),
            None if changeset.attributes.contains_key(&self.attribute) => {
                known(self.validate(subject, context))
            }
            None => Ok(Atomic::NotAtomic(format!(
                "can't atomically run match validation on attribute `{}` that is not changing",
                self.attribute
            ))),
        }
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn describe(&self) -> (String, Keyword) {
        let regex = Value::from(self.regex.clone());
        let vars = Keyword::new().with("field", self.attribute).with("match", regex.clone());
        (format!("must match {regex:?}"), vars)
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

/// Limits for a size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Limits {
    min: Option<usize>,
    max: Option<usize>,
    exact: Option<usize>,
}
impl Limits {
    fn from_options(opts: &Options) -> Result<Self> {
        Ok(Limits {
            min: opts.non_neg_integer("min")?,
            max: opts.non_neg_integer("max")?,
            exact: opts.non_neg_integer("exact")?,
        })
    }
    fn allow(&self, size: usize) -> bool {
        match self.exact {
            Some(exact) => size == exact,
            None => {
                self.min.is_none_or(|min| size >= min) && self.max.is_none_or(|max| size <= max)
            }
        }
    }
    /// The message for the limits that were given: an exact one, a range, a minimum or a maximum.
    fn describe(&self, [exactly, between, at_least, at_most]: [&str; 4]) -> (String, Keyword) {
        let (message, limits) = match self {
            Limits { exact: Some(_), .. } => (exactly, Limits { min: None, max: None, ..*self }),
            Limits { min: Some(_), max: Some(_), .. } => (between, *self),
            Limits { min: Some(_), .. } => (at_least, *self),
            Limits { max: Some(_), .. } => (at_most, *self),
            _ => ("", *self),
        };
        (message.into(), limits.opts())
    }
    fn opts(&self) -> Keyword {
        let limits = [("min", self.min), ("max", self.max), ("exact", self.exact)];
        limits.into_iter().filter_map(|(name, limit)| Some((name, limit?))).collect()
    }
}

/// See [`super::byte_size`].
pub struct ByteSize {
    pub attribute: Atom,
    limits: Limits,
}
impl ByteSize {
    pub(super) fn from_options(attribute: Atom, opts: Keyword) -> Result<Self> {
        let opts = Options::new(opts, &["min", "max", "exact"])?;
        Ok(ByteSize { attribute, limits: Limits::from_options(&opts)? })
    }
}
impl Validation for ByteSize {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Validation.ByteSize")
    }
    fn opts(&self) -> Keyword {
        self.limits.opts().with("attribute", self.attribute)
    }
    fn supports(&self) -> Vec<SubjectKind> {
        ANY_SUBJECT.to_vec()
    }
    fn validate(&self, subject: SubjectRef<'_>, _context: &Context) -> Result<()> {
        let value = subject.get_argument_or_attribute(self.attribute);
        if value.is_nil() {
            return Ok(());
        }
        let size = match &value {
            Value::Binary(bytes) => bytes.len(),
            value => text_of(subject, self.attribute, value)?.len(),
        };
        if self.limits.allow(size) {
            return Ok(());
        }
        let (message, vars) = self.describe();
        Err(error_for(ErrorKind::InvalidAttribute, subject, self.attribute, value, &message, vars))
    }
    fn atomic(
        &self,
        subject: SubjectRef<'_>,
        context: &Context,
    ) -> Result<Atomic<Vec<AtomicValidation>>> {
        let is_atomic = subject
            .as_changeset()
            .is_some_and(|c| c.atomics.iter().any(|(name, _)| *name == self.attribute));
        if is_atomic {
            return Ok(Atomic::NotAtomic(format!(
                "can't atomically run byte size validation on attribute `{}` that is being \
                 atomically changed",
                self.attribute
            )));
        }
        if let Some(reason) = unknown_value(subject, self.attribute, "byte size") {
            return Ok(Atomic::NotAtomic(reason));
        }
        known(self.validate(subject, context))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn describe(&self) -> (String, Keyword) {
        self.limits.describe([
            error_message("must have byte size of exactly %{exact}"),
            error_message("must have byte size of between %{min} and %{max}"),
            error_message("must have byte size of at least %{min}"),
            error_message("must have byte size of no more than %{max}"),
        ])
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

/// See [`super::string_length`].
pub struct StringLength {
    pub attribute: Atom,
    limits: Limits,
    /// What to count. Defaults to the configuration.
    pub count: Option<LengthCount>,
}
impl StringLength {
    pub(super) fn from_options(attribute: Atom, opts: Keyword) -> Result<Self> {
        let opts = Options::new(opts, &["min", "max", "exact", "count"])?;
        let count = match opts.atom("count")?.as_ref().map(Atom::as_str) {
            None => None,
            Some("graphemes") => Some(LengthCount::Graphemes),
            Some("codepoints") => Some(LengthCount::Codepoints),
            Some("bytes") => Some(LengthCount::Bytes),
            Some(other) => {
                let expected = "one of [:graphemes, :codepoints, :bytes]";
                return Err(invalid("count", expected, &Value::atom(other)));
            }
        };
        Ok(StringLength { attribute, limits: Limits::from_options(&opts)?, count })
    }
    fn count_name(count: LengthCount) -> &'static str {
        match count {
            LengthCount::Graphemes => "graphemes",
            LengthCount::Codepoints => "codepoints",
            LengthCount::Bytes => "bytes",
        }
    }
    fn check(&self, subject: SubjectRef<'_>, value: Value) -> Result<()> {
        if value.is_nil() {
            return Ok(());
        }
        let text = text_of(subject, self.attribute, &value)?;
        let count = self.count.unwrap_or_else(|| config::get().default_string_length_count);
        if self.limits.allow(string_length(&text, count)) {
            return Ok(());
        }
        let (message, vars) = self.describe();
        let kind = ErrorKind::InvalidAttribute;
        Err(error_for(kind, subject, self.attribute, text.into(), &message, vars))
    }
}
impl Validation for StringLength {
    fn name(&self) -> Atom {
        atom!("Ash.Resource.Validation.StringLength")
    }
    fn opts(&self) -> Keyword {
        let count = self.count.map(|count| Atom::new(Self::count_name(count)));
        self.limits.opts().with("count", count).with("attribute", self.attribute)
    }
    fn supports(&self) -> Vec<SubjectKind> {
        ANY_SUBJECT.to_vec()
    }
    fn validate(&self, subject: SubjectRef<'_>, _context: &Context) -> Result<()> {
        self.check(subject, subject.get_argument_or_attribute(self.attribute))
    }
    fn atomic(
        &self,
        subject: SubjectRef<'_>,
        context: &Context,
    ) -> Result<Atomic<Vec<AtomicValidation>>> {
        if subject.fetch_argument(self.attribute).is_some() {
            return known(self.validate(subject, context));
        }
        // Without an explicit choice the data layer counts the way it can.
        let configured = config::get().default_string_length_count;
        let count =
            self.count.or(Some(configured).filter(|count| *count != LengthCount::Graphemes));
        if count == Some(LengthCount::Graphemes) {
            let atomics = subject.as_changeset().map(|c| c.atomics.as_slice()).unwrap_or_default();
            let atomic = atomics.iter().find(|(name, _)| *name == self.attribute);
            return match atomic.map(|(_, value)| value.to_value()) {
                None => match unknown_value(subject, self.attribute, "string length") {
                    Some(reason) => Ok(Atomic::NotAtomic(reason)),
                    None => known(self.validate(subject, context)),
                },
                Some(Some(value)) => known(self.check(subject, value)),
                Some(None) => Ok(Atomic::NotAtomic(format!(
                    "can't atomically run string length validation counting graphemes on \
                     attribute `{}` that is being atomically changed. Use `count: :codepoints` or \
                     `count: :bytes`.",
                    self.attribute
                ))),
            };
        }
        let mut args = vec![Expr::atomic_ref(self.attribute)];
        args.extend(count.map(|count| Expr::from(Atom::new(Self::count_name(count)))));
        let length = Expr::call("string_length", args);
        let Limits { min, max, exact } = self.limits;
        let limits = [
            ("min", min, "<", error_message("must have length of at least %{min}")),
            ("max", max, ">", error_message("must have length of at most %{max}")),
            ("exact", exact, "!=", error_message("must have length of exactly %{exact}")),
        ];
        let checks = limits.into_iter().filter_map(|(name, limit, failed, message)| {
            let limit = Expr::from(limit?);
            let check = AtomicCheck {
                field: self.attribute,
                failed: Expr::op(failed, length.clone(), limit.clone()),
                value: atomic_error_value(subject, self.attribute),
                message: message.into(),
                vars: vec![(name, limit)],
            };
            Some(check.build(context))
        });
        Ok(Atomic::Atomic(checks.collect()))
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn describe(&self) -> (String, Keyword) {
        self.limits.describe([
            error_message("must have length of exactly %{exact}"),
            error_message("must have length of between %{min} and %{max}"),
            error_message("must have length of at least %{min}"),
            error_message("must have length of no more than %{max}"),
        ])
    }
    fn temporal_safe(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}
