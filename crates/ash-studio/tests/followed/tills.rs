//! Types in another file, some of them with the same names as in `main.rs`.

use ash::prelude::*;

pub struct Till {
    pub number: i64,
}
impl Till {
    /// Never touches the money.
    #[allow(dead_code)]
    pub fn look(&self) -> Result<Value> {
        Ok(self.number.into())
    }
}
/// The same name as the one in `main.rs`.
pub struct Charge;
impl ash::resource::change::Change for Charge {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        changeset.force_change_attribute("state", "looked at")
    }
}
