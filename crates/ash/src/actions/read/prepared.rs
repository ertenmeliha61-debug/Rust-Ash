//! Reads that stop right before the data layer.

use super::ReadOptions;
use super::hooks::NotificationScope;
use super::pagination::{Count, is_paginated, to_page};
use super::pipeline::{
    Loaded, Plan, Prepared, add_read_metadata, finish, invalid, plan, prepare,
    prepare_for_data_layer, run_in_data_layer,
};
use crate::data_layer::DlQuery;
use crate::error::to_error_class;
use crate::page::Results;
use crate::process;
use crate::{Action, Query, Record, Result};
use std::sync::Arc;

/// A read that was prepared and authorized, but not run. See [`crate::data_layer_query`].
#[derive(Clone)]
pub struct DataLayerRead {
    /// The query for the data layer.
    pub query: DlQuery,
    /// The query that it was made from.
    pub ash_query: Query,
    plan: Plan,
    prepared: Prepared,
    count: Count,
}
impl DataLayerRead {
    pub(super) fn new(query: Query, action: Arc<Action>, options: &ReadOptions) -> Result<Self> {
        let plan = plan(query, action, options)?;
        let (query, original) = prepare(&plan).map_err(|error| invalid(&plan.query, error))?;
        let mut ran = query.clone();
        let authorized = Plan { query, ..plan.clone() };
        let (prepared, count) = prepare_for_data_layer(authorized, &original, true, &mut ran)
            .map_err(|error| invalid(&ran, error))?;
        Ok(DataLayerRead {
            query: prepared.data_layer_query.clone(),
            ash_query: prepared.query.clone(),
            plan,
            prepared,
            count,
        })
    }

    /// The total number of records, when the page asks for it.
    pub fn count(&self) -> Result<Option<usize>> {
        self.count.get().map_err(to_error_class)
    }
    /// Runs the data layer query, which may have been changed, and the after action hooks. Returns
    /// a page when the read is paginated. Nothing is loaded yet on the records, see
    /// [`DataLayerRead::load`].
    pub fn run(&self, query: DlQuery) -> Result<Results> {
        let scope = NotificationScope::start();
        let prepared = Prepared { data_layer_query: query, ..self.prepared.clone() };
        let mut ran = prepared.query.clone();
        let mut loaded = run_in_data_layer(prepared, scope.send, &mut ran)
            .map_err(|error| to_error_class(invalid(&ran, error)))?;
        add_read_metadata(&mut loaded.records, &loaded.query);
        self.page(loaded.records, &loaded.query)
    }
    /// Loads the relationships and calculations on records that the data layer did not. Takes what
    /// [`DataLayerRead::run`] returned, or the records that the data layer returned for the query,
    /// which become a page when the read is paginated.
    pub fn load(&self, results: Results) -> Result<Results> {
        let load = |records: Vec<Record>| {
            let loaded = Loaded {
                records,
                count: None,
                at_runtime: self.prepared.at_runtime.clone(),
                in_query: self.prepared.in_query.clone(),
                query: self.ash_query.clone(),
            };
            // The limit of threads belongs to each load, since anybody can load at any time.
            process::limited(self.plan.opts.max_concurrency, || finish(loaded, &self.plan, None))
                .map(|(records, _)| records)
                .map_err(to_error_class)
        };
        match results {
            Results::List(records) => self.page(load(records)?, &self.ash_query),
            page => page.map_records(load),
        }
    }
    fn page(&self, records: Vec<Record>, ran: &Query) -> Result<Results> {
        let query = &self.plan.query;
        match &query.action {
            Some(action) if is_paginated(query, action, false) => {
                to_page(records, action, self.count()?, query, ran, &self.plan.opts)
                    .map(|page| Results::Page(Box::new(page)))
                    .map_err(to_error_class)
            }
            _ => Ok(Results::List(records)),
        }
    }
}
