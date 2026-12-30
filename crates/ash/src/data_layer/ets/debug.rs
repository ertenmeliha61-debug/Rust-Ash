//! Debug messages about what is written.

use super::EtsQuery;
use crate::config::{LogLevel, log_with};
use crate::data_layer::BulkCreateOptions;
use crate::data_layer::memory::format_changes;
use crate::{Changeset, Resource};

pub(super) fn created(resource: Resource, changeset: &Changeset) {
    log_with(LogLevel::Debug, || {
        format!("Creating {resource:?}:\n\nSetting {}", format_changes(changeset))
    });
}
pub(super) fn bulk_created(
    resource: Resource,
    changesets: &[Changeset],
    options: &BulkCreateOptions,
) {
    log_with(LogLevel::Debug, || {
        let changes: Vec<String> = changesets.iter().map(format_changes).collect();
        let operation = super::memory::describe_bulk_create(changesets.len(), options);
        format!("{operation} {resource:?}:\n\n{}", changes.join("\n"))
    });
}
pub(super) fn updated(resource: Resource, changeset: &Changeset) {
    log_with(LogLevel::Debug, || {
        let key = changeset.data_record().map(|record| record.primary_key()).unwrap_or_default();
        let key = match key.values().next() {
            Some(value) if key.len() == 1 => format!("{value:?}"),
            _ => format!("{key:?}"),
        };
        format!("Updating {resource:?} {key}:\n\nSetting {}", format_changes(changeset))
    });
}
pub(super) fn query_updated(resource: Resource, query: &EtsQuery, changeset: &Changeset) {
    log_with(LogLevel::Debug, || {
        let query = describe(resource, query, " matching filter");
        format!("ETS: Updating {query}:\n\nSetting {}", format_changes(changeset))
    });
}
pub(super) fn query_destroyed(resource: Resource, query: &EtsQuery) {
    log_with(LogLevel::Debug, || {
        format!("ETS: Destroying {}", describe(resource, query, " where"))
    });
}

fn describe(resource: Resource, query: &EtsQuery, filter_prefix: &str) -> String {
    let limit = query.limit.map(|limit| format!("{limit} ")).unwrap_or_default();
    let offset = match query.offset {
        0 => String::new(),
        offset => format!(" skipping {offset} records"),
    };
    let sort = match &query.sort[..] {
        [] => String::new(),
        sort => format!(" sorted by {sort:?}"),
    };
    let filter = query
        .filter
        .as_ref()
        .and_then(|filter| filter.expression.as_ref())
        .map(|expr| format!("{filter_prefix} `{expr:?}`"))
        .unwrap_or_default();
    format!("{limit}{resource:?}{offset}{sort}{filter}")
}
