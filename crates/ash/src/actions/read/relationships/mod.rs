//! Loading of relationships.
//!
//! The related records of all source records are read with a single query wherever possible. When
//! the relationship or its query has something that applies to each source record on its own, such
//! as a limit, that needs a lateral join of the data layer. Without support for that, it is done in
//! memory.

mod attach;
mod fetch;
mod lateral;
mod parents;
mod query;
mod through;

pub use parents::{filter_by_parents, has_parent_expr, resolve_parent_in_filter};
pub(crate) use query::apply_sort;
pub use query::related_query;

use crate::data_layer::{self, Feature};
use crate::error::to_error_class;
use crate::resource::Relationship;
use crate::resource::manual::ManualRelationship;
use crate::value::{ForbiddenField, NotLoadedType};
use crate::{AshError, Atom, ErrorClass, ErrorKind, Query, Record, Resource, Result, Value};
use fetch::{Request, Response};
use std::sync::Arc;

/// Loads the relationships of a query on records. With `lazy`, the ones that are loaded already are
/// kept, and only what is missing on the related records is loaded. `reuse_values` keeps values
/// that calculations need.
pub fn load(
    mut records: Vec<Record>,
    query: &Query,
    lazy: bool,
    reuse_values: bool,
    max_concurrency: Option<usize>,
) -> Result<Vec<Record>> {
    if records.is_empty() || query.load.is_empty() {
        return Ok(records);
    }
    let mut requests = Vec::with_capacity(query.load.len());
    for (name, related) in &query.load {
        requests.push(Request::prepare(*name, related.as_deref(), query, &records, lazy)?);
    }
    let responses: Vec<Result<Response>> = {
        let records = &records;
        let fetch = move |request: &Request| request.fetch(query, records, reuse_values);
        if data_layer::can(query.resource, Feature::AsyncEngine) {
            let jobs = requests
                .iter()
                .map(|request| {
                    Box::new(move || fetch(request))
                        as Box<dyn FnOnce() -> Result<Response> + Send + '_>
                })
                .collect();
            crate::process::run_all(jobs, max_concurrency, &query.private.tracer)
        } else {
            requests.iter().map(fetch).collect()
        }
    };
    for (request, response) in requests.iter().zip(responses) {
        let relationship = request.relationship();
        match response {
            Ok(response) => attach::attach(&mut records, request, response)?,
            Err(error) => {
                let error = to_error_class(error);
                if !relationship.allow_forbidden_field || error.class() != ErrorClass::Forbidden {
                    return Err(error.at_path(&[Value::Atom(relationship.name)]));
                }
                let forbidden = Value::ForbiddenField(Arc::new(ForbiddenField {
                    field: relationship.name,
                    kind: NotLoadedType::Relationship,
                    original_value: Value::Nil,
                }));
                for record in &mut records {
                    record.fields.insert(relationship.name, forbidden.clone());
                }
            }
        }
    }
    Ok(records)
}

fn find_relationship(resource: Resource, name: Atom) -> Result<Arc<Relationship>> {
    resource.relationship(name).cloned().ok_or_else(|| {
        AshError::new(ErrorKind::NoSuchQueryRelationship)
            .resource(resource)
            .with("relationship", name)
    })
}
/// The most records that a relationship relates to each source record.
fn relationship_limit(relationship: &Relationship) -> Option<usize> {
    if !relationship.is_many() && relationship.from_many { Some(1) } else { relationship.limit }
}
fn manual_module(relationship: &Relationship) -> Option<&dyn ManualRelationship> {
    relationship.manual.as_deref()
}
