use ash::prelude::*;

#[allow(dead_code)]
pub fn remove() -> Result<Value> {
    crate::execute("SELECT energy FROM wallets")
}
