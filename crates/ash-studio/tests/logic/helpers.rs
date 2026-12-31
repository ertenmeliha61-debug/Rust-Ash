//! Functions in another file than the resource that uses them.

use ash::prelude::*;

const MINIMUM: i128 = 10;

/// Small amounts cost more than they bring.
pub fn is_worth_it(invoice: &Record) -> bool {
    invoice.value("amount").as_int().unwrap_or(0) >= MINIMUM
}
pub fn count_down(number: i64) -> Result<i64> {
    if number == 0 {
        return Ok(0);
    }
    count_down(number - 1)
}
// Stands for a database
pub fn execute(_sql: &str) -> Result<i64> {
    Ok(0)
}
