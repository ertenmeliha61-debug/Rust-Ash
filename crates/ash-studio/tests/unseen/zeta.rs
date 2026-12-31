use ash::prelude::*;

/// Takes the money.
pub fn pay() -> Result<Value> {
    crate::execute("UPDATE wallets SET energy = energy - 1")
}
pub fn settle() -> Result<Value> {
    crate::execute("UPDATE wallets SET energy = energy - 1")
}
