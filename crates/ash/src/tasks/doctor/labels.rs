//! The names for people, see [`Labels`].

use super::{Finding, few, member, short};
use crate::resource::RelationshipType;
use crate::{Labels, Resource};

const LANGUAGES: [&str; 5] = ["ko", "ja", "en", "zh-TW", "zh-CN"];

/// Which public names have no translation. One finding for all names that lack the same languages.
pub(super) fn check(resources: &[Resource]) -> Vec<Finding> {
    let mut found: Vec<(Vec<&str>, Vec<String>)> = vec![];
    for (name, labels) in resources.iter().flat_map(|resource| names(*resource)) {
        let is_missing =
            |language: &&str| labels.get(language).is_none_or(|text| text.trim().is_empty());
        let missing: Vec<&str> = LANGUAGES.into_iter().filter(is_missing).collect();
        match found.iter_mut().find(|(languages, _)| *languages == missing) {
            _ if missing.is_empty() => {}
            Some((_, names)) => names.push(name),
            None => found.push((missing, vec![name])),
        }
    }
    let finding = |(languages, names): (Vec<&str>, Vec<String>)| {
        let written: Vec<String> = languages
            .iter()
            .map(|language| format!("{}: \"..\"", language.replace('-', "_")))
            .collect();
        let (count, verb) = match names.len() {
            1 => ("1 name".to_owned(), "has"),
            count => (format!("{count} names"), "have"),
        };
        Finding::hint(
            format!("{count} {verb} no translation in {}: {}.", languages.join(", "), few(&names)),
            format!("Add `labels: [{}]`.", written.join(", ")),
        )
    };
    found.into_iter().map(finding).collect()
}

/// Everything of a resource that people get to see, and what it is called.
fn names(resource: Resource) -> Vec<(String, Labels)> {
    let mut names = vec![(short(resource), resource.dsl.labels.clone())];
    // The key of a `belongs_to` is called like the relationship
    let is_key = |name| {
        let mut relationships = resource.relationships().iter();
        relationships
            .any(|r| r.type_ == RelationshipType::BelongsTo && r.source_attribute == Some(name))
    };
    let attributes = resource.public_attributes().filter(|attribute| !is_key(attribute.name));
    let fields = (attributes.map(|field| (field.name, &field.labels)))
        .chain(resource.public_relationships().map(|field| (field.name, &field.labels)))
        .chain(resource.public_calculations().map(|field| (field.name, &field.labels)))
        .chain(resource.public_aggregates().map(|field| (field.name, &field.labels)));
    names.extend(fields.map(|(name, labels)| (member(resource, name), labels.or_usual(&name))));
    for action in resource.public_actions() {
        let action_name = member(resource, action.name);
        let arguments = action.arguments.iter().filter(|argument| argument.public);
        let arguments = arguments.map(|argument| {
            (format!("{action_name}({})", argument.name), argument.labels.or_usual(&argument.name))
        });
        let arguments: Vec<_> = arguments.collect();
        names.push((action_name, action.labels.or_usual_action(&action.name)));
        names.extend(arguments);
    }
    names
}
