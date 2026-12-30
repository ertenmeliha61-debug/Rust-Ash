//! Verifiers that data layers can add to their resources.

use crate::resource::verifiers::Verifier;
use crate::{Resource, Result};

/// Requires `pre_check_with` on every identity, for data layers that can not enforce identities
/// themselves.
pub struct RequirePreCheckWith;
impl Verifier for RequirePreCheckWith {
    fn verify(&self, resource: Resource) -> Result<()> {
        let names: Vec<&str> = (resource.identities().iter())
            .filter(|identity| identity.pre_check_with.is_none())
            .map(|identity| identity.name.as_str())
            .collect();
        if names.is_empty() {
            return Ok(());
        }
        Err(resource.error(
            &[],
            format!(
                "The data layer does not support native checking of identities.\n\n\
                 Identities: {}\n\n\
                 Must specify the `pre_check_with` option.\n",
                names.join(", ")
            ),
        ))
    }
}
