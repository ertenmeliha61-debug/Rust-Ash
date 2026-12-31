use ash::prelude::*;

/// Only looks at the balance.
#[allow(dead_code)]
pub fn pay() -> Result<Value> {
    crate::execute("SELECT energy FROM wallets")
}
