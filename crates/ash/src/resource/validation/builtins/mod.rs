//! The validations that come with Ash. Definitions use them by name:
//! `validate compare(:score, greater_than: 0)`.
//!
//! Most of them work on attributes and arguments alike. Values can be templates such as
//! `^arg(:limit)`.

mod changing;
mod compare;
mod composed;
mod equality;
mod other;
mod presence;
mod support;
mod text;

pub use changing::{Changing, Confirm};
pub use compare::{Compare, Comparison};
pub use composed::{All, Any, Negate};
pub use equality::{ArgumentEquals, ArgumentIn, AttributeEquals, DataOneOf, OneOf};
pub use other::{ActionIs, Expression, PreFlightAuthorization};
pub use presence::{Present, Required};
pub use text::{ByteSize, Match, StringLength};

use super::{IntoValidation, SubjectKind, Validation};
use crate::{AshError, Atom, Context, Expr, Keyword, Result, SubjectRef};
use std::sync::Arc;

/// The validation for a built in, or one that reports wrong options when the resource is built.
fn checked<V: Validation>(name: &str, validation: Result<V>) -> Arc<dyn Validation> {
    match validation {
        Ok(validation) => Arc::new(validation),
        Err(error) => Arc::new(Invalid { name: Atom::new(name), error }),
    }
}
struct Invalid {
    name: Atom,
    error: AshError,
}
impl Validation for Invalid {
    fn name(&self) -> Atom {
        self.name
    }
    fn init(&self) -> Result<()> {
        Err(self.error.clone())
    }
    fn supports(&self) -> Vec<SubjectKind> {
        support::ANY_SUBJECT.to_vec()
    }
    fn validate(&self, _subject: SubjectRef<'_>, _context: &Context) -> Result<()> {
        Err(self.error.clone())
    }
}

// Values
/// The value is one of a list. `nil` is allowed.
pub fn one_of(attribute: impl Into<Atom>, values: impl Into<Expr>) -> Arc<dyn Validation> {
    Arc::new(OneOf { attribute: attribute.into(), values: values.into() })
}
/// The value before the action is one of a list.
pub fn data_one_of(attribute: impl Into<Atom>, values: impl Into<Expr>) -> Arc<dyn Validation> {
    Arc::new(DataOneOf { attribute: attribute.into(), values: values.into() })
}
/// The same as [`one_of`].
pub fn attribute_in(attribute: impl Into<Atom>, list: impl Into<Expr>) -> Arc<dyn Validation> {
    one_of(attribute, list)
}
pub fn attribute_equals(attribute: impl Into<Atom>, value: impl Into<Expr>) -> Arc<dyn Validation> {
    Arc::new(AttributeEquals { attribute: attribute.into(), value: value.into(), negated: false })
}
pub fn attribute_does_not_equal(
    attribute: impl Into<Atom>,
    value: impl Into<Expr>,
) -> Arc<dyn Validation> {
    Arc::new(AttributeEquals { attribute: attribute.into(), value: value.into(), negated: true })
}
pub fn argument_equals(argument: impl Into<Atom>, value: impl Into<Expr>) -> Arc<dyn Validation> {
    Arc::new(ArgumentEquals { argument: argument.into(), value: value.into(), negated: false })
}
pub fn argument_does_not_equal(
    argument: impl Into<Atom>,
    value: impl Into<Expr>,
) -> Arc<dyn Validation> {
    Arc::new(ArgumentEquals { argument: argument.into(), value: value.into(), negated: true })
}
pub fn argument_in(argument: impl Into<Atom>, list: impl Into<Expr>) -> Arc<dyn Validation> {
    Arc::new(ArgumentIn { argument: argument.into(), list: list.into() })
}
/// Compares a value. Options: `greater_than`, `greater_than_or_equal_to`, `less_than`,
/// `less_than_or_equal_to`, `is_equal`, `is_not_equal`, and `is_nil` with a boolean.
///
/// They take values, functions without arguments, or names of attributes and arguments. Use
/// `{:value, :name}` for an atom that is not a name. `nil` passes everything but `is_nil: false`.
pub fn compare(attribute: impl Into<Atom>, opts: Keyword) -> Arc<dyn Validation> {
    checked("Ash.Resource.Validation.Compare", Compare::from_options(attribute.into(), opts))
}
/// The same as [`compare`].
pub fn numericality(attribute: impl Into<Atom>, opts: Keyword) -> Arc<dyn Validation> {
    compare(attribute, opts)
}
/// Two values are equal, for example a password and its confirmation.
pub fn confirm(field: impl Into<Atom>, confirmation: impl Into<Atom>) -> Arc<dyn Validation> {
    Arc::new(Confirm { field: field.into(), confirmation: confirmation.into() })
}

// Text
/// The value matches a regular expression.
pub fn matches(attribute: impl Into<Atom>, regex: impl AsRef<str>) -> Arc<dyn Validation> {
    let validation = Match::new(attribute.into(), regex.as_ref());
    checked("Ash.Resource.Validation.Match", validation)
}
/// The length of a string. Options: `min`, `max`, `exact`, and `count`: what to count,
/// `:graphemes`, `:codepoints` or `:bytes`.
pub fn string_length(attribute: impl Into<Atom>, opts: Keyword) -> Arc<dyn Validation> {
    let validation = StringLength::from_options(attribute.into(), opts);
    checked("Ash.Resource.Validation.StringLength", validation)
}
/// The number of bytes of a string. Options: `min`, `max` and `exact`.
pub fn byte_size(attribute: impl Into<Atom>, opts: Keyword) -> Arc<dyn Validation> {
    checked("Ash.Resource.Validation.ByteSize", ByteSize::from_options(attribute.into(), opts))
}

// Presence
/// Attributes, arguments or relationships have a value. Options: `at_least`, `at_most` and `exactly`
/// say how many of them; all by default.
pub fn present(names: Vec<Atom>, opts: Keyword) -> Arc<dyn Validation> {
    checked("Ash.Resource.Validation.Present", Present::from_options(names, opts, false))
}
/// [`present`] that ignores arguments with the same names.
pub fn attributes_present(names: Vec<Atom>, opts: Keyword) -> Arc<dyn Validation> {
    let validation = Present::from_options(names, opts, true);
    checked("Ash.Resource.Validation.AttributesPresent", validation)
}
/// Attributes, arguments or relationships have no value. Options: `at_least`, `at_most` and `exactly`
/// say how many of them; all by default.
pub fn absent(names: Vec<Atom>, opts: Keyword) -> Arc<dyn Validation> {
    checked("Ash.Resource.Validation.Present", Present::absent(names, opts, false))
}
/// [`absent`] that ignores arguments with the same names.
pub fn attributes_absent(names: Vec<Atom>, opts: Keyword) -> Arc<dyn Validation> {
    checked("Ash.Resource.Validation.AttributesPresent", Present::absent(names, opts, true))
}
/// Every attribute or argument has a value. Reports each missing one.
pub fn required(names: Vec<Atom>) -> Arc<dyn Validation> {
    Arc::new(Required { attributes: names })
}

// Changes
/// An attribute or relationship is changing. Options: `from` and `to` for the values, and
/// `touching?` to include attributes that are set to the value they already have.
pub fn changing(field: impl Into<Atom>, opts: Keyword) -> Arc<dyn Validation> {
    checked("Ash.Resource.Validation.Changing", Changing::from_options(field.into(), opts))
}

// Actions
/// The action has one of the names.
pub fn action_is(actions: Vec<Atom>) -> Arc<dyn Validation> {
    Arc::new(ActionIs { actions })
}
/// The action is only checked for authorization, as `can` does, and does not run.
pub fn pre_flight_authorization() -> Arc<dyn Validation> {
    Arc::new(PreFlightAuthorization)
}

// Compositions
/// Passes when the given validation fails.
pub fn negate(validation: impl IntoValidation) -> Arc<dyn Validation> {
    Arc::new(Negate { validation: validation.into_validation() })
}
/// At least one of the validations passes.
pub fn any(validations: Vec<Arc<dyn Validation>>) -> Arc<dyn Validation> {
    Arc::new(Any { validations })
}
/// All of the validations pass.
pub fn all(validations: Vec<Arc<dyn Validation>>) -> Arc<dyn Validation> {
    Arc::new(All { validations })
}
/// Fails with `error` when `condition` is true. Both are expressions that the data layer evaluates;
/// `error` usually is a call of the function `error`.
pub fn expression(condition: impl Into<Expr>, error: impl Into<Expr>) -> Arc<dyn Validation> {
    Arc::new(Expression { condition: condition.into(), error: error.into() })
}
