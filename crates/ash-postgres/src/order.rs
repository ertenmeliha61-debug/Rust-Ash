//! The order of records, with its expressions apart from the statement.

use crate::types::quote;

/// What records are sorted by: expressions, each with its direction.
#[derive(Clone, Debug, Default)]
pub(crate) struct Order(pub Vec<(String, String)>);

impl Order {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// What comes after `ORDER BY`.
    pub fn clause(&self) -> String {
        self.sorted_by(|_, expression| expression.to_owned())
    }
    /// The expressions as further columns of a subquery, so that the statement around it can repeat
    /// the order. Only the outermost `ORDER BY` counts.
    pub fn columns(&self) -> String {
        let columns = self.0.iter().enumerate();
        columns
            .map(|(index, (expression, _))| format!(", {expression} AS {}", name(index)))
            .collect()
    }
    /// What comes after `ORDER BY` around a subquery with these columns.
    pub fn by_columns(&self, prefix: &str) -> String {
        self.sorted_by(|index, _| format!("{prefix}{}", name(index)))
    }
    fn sorted_by(&self, by: impl Fn(usize, &str) -> String) -> String {
        let items = self.0.iter().enumerate();
        let items = items.map(|(index, (expression, direction))| {
            format!("{} {direction}", by(index, expression))
        });
        items.collect::<Vec<_>>().join(", ")
    }
}
/// A name that no column of a table has.
fn name(index: usize) -> String {
    quote(&format!("ash_postgres.order_{index}"))
}
