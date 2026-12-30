//! Transformers for policies.

use super::super::*;
use crate::Result;
use crate::config;
use crate::policy::{FieldSelection, PrivateFields};

/// Resolves `:*` in field policies, and checks that every field is covered.
pub(super) fn add_missing_field_policies(dsl: &mut ResourceDsl) -> Result<()> {
    if dsl.policies.field_policies.is_empty() {
        return Ok(());
    }
    let private_fields =
        *dsl.policies.private_fields.get_or_insert(config::get().private_fields_policy);
    let include_private = private_fields == PrivateFields::Include;
    let fields: Vec<Atom> = (dsl.aggregates.iter().map(|a| (a.name, a.public)))
        .chain(dsl.calculations.iter().map(|c| (c.name, c.public)))
        .chain(dsl.attributes.iter().filter(|a| !a.primary_key).map(|a| (a.name, a.public)))
        .filter(|(_, public)| *public || include_private)
        .map(|(name, _)| name)
        .collect();

    let mut covered: Vec<Atom> = vec![];
    for policy in &mut dsl.policies.field_policies {
        let names = match &policy.fields {
            FieldSelection::All => fields.clone(),
            FieldSelection::AllExcept(except) => {
                fields.iter().filter(|name| !except.contains(name)).copied().collect()
            }
            FieldSelection::Fields(names) => names.clone(),
        };
        covered.extend(names.iter().filter(|name| !covered.contains(name)).collect::<Vec<_>>());
        policy.fields = FieldSelection::Fields(names);
    }

    let invalid: Vec<Atom> =
        covered.iter().filter(|name| !fields.contains(name)).copied().collect();
    if !invalid.is_empty() {
        return Err(dsl.error(
            &["field_policies"],
            format!(
                "Invalid field reference(s) in field policy: {invalid:?}\n\n\
                 Only non primary-key, public attributes, calculations and aggregates are \
                 supported.\n"
            ),
        ));
    }
    let missing: Vec<Atom> =
        fields.iter().filter(|name| !covered.contains(name)).copied().collect();
    if !missing.is_empty() {
        return Err(dsl.error(
            &["field_policies"],
            format!(
                "Missing field reference(s) in field policies: {missing:?}\n\n\
                 If any field policies are present, *all* public, non-primary key fields must be \
                 accounted for.\n\n\
                 To create a catch-all field policy that allows any fields that aren't covered\n\
                 by other policies, use:\n\n    \
                 field_policy :* {{\n      authorize_if always()\n    }}\n\n\
                 Keep in mind that all policies relevant to a given field must pass, so this \
                 will\nnot override other field policies.\n"
            ),
        ));
    }
    Ok(())
}
