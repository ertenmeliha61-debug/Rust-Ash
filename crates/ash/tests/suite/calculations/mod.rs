//! Tests for calculations: in the data layer and at runtime, and everything they depend on.

mod arguments;
mod authorization;
mod dependencies;
mod embedded;
mod related;
mod users;

use ash::CalculationContext;
use ash::prelude::*;
use ash::resource::calculation::Calculation;

/// A calculation made of its load statement, and a function of each record.
pub struct Each {
    pub load: fn() -> LoadStatement,
    pub run: fn(&Record, &CalculationContext) -> Value,
}
impl Calculation for Each {
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        (self.load)()
    }
    fn calculate(
        &self,
        records: &[Record],
        ctx: &CalculationContext,
    ) -> Result<Option<Vec<Value>>> {
        Ok(Some(records.iter().map(|record| (self.run)(record, ctx)).collect()))
    }
}

/// The values of a field of all records as a sorted list.
fn sorted(records: impl IntoIterator<Item = Record>, field: &str) -> Value {
    let mut values: Vec<Value> = records.into_iter().map(|record| record.value(field)).collect();
    values.sort();
    values.into()
}
fn calculated(record: &Record, name: &str) -> Value {
    record.calculations.get_name(name).cloned().unwrap_or_default()
}
fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}
