//! Transformers for identities.

use super::super::*;
use crate::Result;

pub(super) fn set_eager_check_with(dsl: &mut ResourceDsl) -> Result<()> {
    let domain = dsl.domain;
    let missing = dsl.identities.iter_mut().find_map(|identity| {
        identity.eager_check |= identity.eager_check_with.is_some();
        if identity.eager_check {
            identity.eager_check_with = identity.eager_check_with.or(domain);
        }
        (identity.eager_check && identity.eager_check_with.is_none()).then_some(identity.name)
    });
    check_inferred(dsl, missing, "eager_check")
}

pub(super) fn set_pre_check_with(dsl: &mut ResourceDsl) -> Result<()> {
    let domain = dsl.domain;
    let missing = dsl.identities.iter_mut().find_map(|identity| {
        identity.pre_check |= identity.pre_check_with.is_some();
        if identity.pre_check {
            identity.pre_check_with = identity.pre_check_with.or(domain);
        }
        (identity.pre_check && identity.pre_check_with.is_none()).then_some(identity.name)
    });
    check_inferred(dsl, missing, "pre_check")
}

fn check_inferred(dsl: &ResourceDsl, missing: Option<Atom>, option: &str) -> Result<()> {
    match missing {
        None => Ok(()),
        Some(identity) => Err(dsl.error(
            &["identities", &identity, &format!("{option}?")],
            format!(
                "Cannot infer {option}_with, because the domain is not specified on this \
                 resource.\"\n"
            ),
        )),
    }
}
