//! Boolean expressions and SAT solving, the Rust counterpart of the `crux` library that Ash uses.
//!
//! Build an [`Expression`] over variables of any type, turn it into a [`Formula`], and ask whether
//! it can be satisfied, or in which ways:
//!
//! ```
//! use ash_sat::{Expression, Formula, ScenarioOptions};
//!
//! let (a, b) = (Expression::var("a"), Expression::var("b"));
//! let formula = Formula::from_expression(&a.or(b));
//! assert!(formula.is_satisfiable());
//! assert_eq!(
//!     formula.satisfying_scenarios(&ScenarioOptions::default()),
//!     vec![vec![("a", true)], vec![("b", true)]]
//! );
//! ```
//!
//! Variables only have to be comparable for equality, so anything can be one.

mod expression;
mod formula;
mod laws;
mod render;
mod scenarios;
mod simplify;
mod solver;

pub use expression::Expression;
pub use formula::Formula;
pub use scenarios::{DecisionTree, Scenario, ScenarioOptions};
