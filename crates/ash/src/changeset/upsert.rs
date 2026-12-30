//! What an upsert writes when the record already exists.

use super::*;
use crate::resource::DefaultValue;

impl Changeset {
    /// The attributes that an upsert overwrites. The keys that the upsert matches on are left out
    /// where the attributes are not given explicitly.
    pub fn expand_upsert_fields(
        fields: &UpsertFields,
        resource: Resource,
        upsert_keys: &[Atom],
    ) -> Vec<Atom> {
        let all_except = |except: &[Atom]| {
            let names = resource.attributes().iter().map(|a| a.name);
            names.filter(|name| !except.contains(name) && !upsert_keys.contains(name)).collect()
        };
        match fields {
            UpsertFields::Fields(names) | UpsertFields::Replace(names) => names.clone(),
            UpsertFields::ReplaceAll => all_except(&[]),
            UpsertFields::ReplaceAllExcept(except) => all_except(except),
        }
    }

    /// The new values of an existing record that an upsert matches: the upsert fields, or everything
    /// that was set other than by a default, and the update defaults.
    pub(crate) fn set_on_upsert(&self, upsert_keys: Option<&[Atom]>) -> Vec<(Atom, Value)> {
        if let Some(fields) = &self.private.upsert_fields {
            return fields.iter().map(|name| (*name, self.get_attribute(*name))).collect();
        }
        let keys = upsert_keys.unwrap_or_else(|| self.resource.primary_key());
        let mut values = self.upsert_update_defaults();
        for name in self.attributes.keys() {
            if self.defaults.contains(name) && !keys.contains(name) {
                continue;
            }
            values.retain(|(other, _)| other != name);
            values.push((*name, self.get_attribute(*name)));
        }
        values
    }
    fn upsert_update_defaults(&self) -> Vec<(Atom, Value)> {
        // Matching defaults are computed once.
        let mut computed: Vec<(&DefaultValue, Value)> = vec![];
        let mut values = vec![];
        for attribute in self.resource.attributes() {
            let Some(default) = &attribute.update_default else { continue };
            let shared = attribute.match_other_defaults && matches!(default, DefaultValue::Lazy(_));
            let value = match computed.iter().find(|(other, _)| shared && *other == default) {
                Some((_, value)) => value.clone(),
                None => {
                    let value = default.resolve();
                    computed.push((default, value.clone()));
                    value
                }
            };
            values.push((attribute.name, value));
        }
        values
    }
}
