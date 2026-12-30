//! The built in functions.
//!
//! Each one is a unit struct that implements [`Function`](crate::expr::Function). Use [`builtin`](crate::expr::function::builtin)
//! to find one by name.

mod data;
mod lists;
mod logic;
mod numbers;
mod ranges;
mod strings;
mod time;

pub use data::{CompositeType, Fragment, FragmentPart, GetPath, Lazy, Type, resolve_type};
pub use lists::{At, CountNils, Has, Intersects, Length};
pub use logic::{Error, If, IsDistinctFrom, IsNil, IsNotDistinctFrom, RequiredError};
pub use numbers::{Minus, Rem, Round};
pub use ranges::{RangeAdjacent, RangeContains, RangeLower, RangeOverlaps, RangeUpper};
pub use strings::{
    Contains, StringDowncase, StringEndsWith, StringJoin, StringLength, StringPosition,
    StringSplit, StringStartsWith, StringTrim, string_length,
};
pub use time::{Ago, DateAdd, DateTimeAdd, FromNow, Now, StartOfDay, Today, datetime_add};
pub(crate) use time::{anchor_relative_time, is_relative_time_function};

use crate::expr::FunctionRef;

/// Every built in function, in the order of `Ash.Filter`'s list.
pub static BUILTINS: &[FunctionRef] = &[
    &Ago,
    &At,
    &CompositeType,
    &Contains,
    &CountNils,
    &DateAdd,
    &DateTimeAdd,
    &Fragment,
    &FromNow,
    &GetPath,
    &Has,
    &IsDistinctFrom,
    &IsNil,
    &IsNotDistinctFrom,
    &If,
    &Intersects,
    &Lazy,
    &Length,
    &Minus,
    &Now,
    &RangeAdjacent,
    &RangeContains,
    &RangeLower,
    &RangeOverlaps,
    &RangeUpper,
    &Error,
    &Rem,
    &Round,
    &Today,
    &Type,
    &StartOfDay,
    &StringDowncase,
    &StringEndsWith,
    &StringJoin,
    &StringLength,
    &StringPosition,
    &StringSplit,
    &StringStartsWith,
    &StringTrim,
];

/// Whether the first argument can be `nil`.
fn first_can_return_nil(args: &[crate::Expr]) -> bool {
    args.first().is_none_or(crate::expr::template::can_return_nil)
}
/// Whether any argument can be `nil`.
fn any_can_return_nil(args: &[crate::Expr]) -> bool {
    args.iter().any(crate::expr::template::can_return_nil)
}
