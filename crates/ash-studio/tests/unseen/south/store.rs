use ash::prelude::*;

pub fn remove() -> Result<Value> {
    crate::execute("UPDATE wallets SET energy = energy - 1")
}
