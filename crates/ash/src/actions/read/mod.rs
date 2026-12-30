//! Read actions.
//!
//! A read goes through these steps: the query is prepared for its action, everything that
//! calculations depend on is added to it, it is authorized, and then translated for the data layer,
//! which runs it. On the records that come back, relationships are loaded and the calculations that
//! the data layer could not do are run. Loading on existing records takes the same path, except
//! that only what is missing is read.

mod authorize;
pub mod calculations;
mod entry;
mod fields;
mod hooks;
mod hydrate;
mod keys;
mod multitenancy;
mod pagination;
mod pipeline;
mod prepared;
pub mod related_authorization;
pub mod relationships;
pub(crate) mod requests;
pub mod scope;
mod state;
pub mod stream;

pub(crate) use crate::can::{ReadAuthorization, authorize_read};
pub use authorize::authorize_related_for_bulk;
pub(crate) use authorize::{
    authorize_requested_aggregate, check_opts, check_query, prepare_for_aggregate,
};
pub use fields::cleanup_field_auth;
pub use hooks::run_authorize_results;
pub use multitenancy::handle_multitenancy;
pub(crate) use multitenancy::{require_requested_aggregate_tenants, restrict_to_tenant};
pub(crate) use pagination::counts_all;
pub use prepared::DataLayerRead;
pub use scope::{
    CalcScope, add_aggregate_context, add_calc_context, add_calc_context_to_expr,
    add_calc_context_to_filter, add_calc_context_to_query, add_calc_context_to_sort, parent_stack,
};
pub use state::{LateralJoin, ReadState};

use crate::page::Page;
use crate::{Action, Opts, Query, Record, Result, Value};
use std::collections::HashMap;
use std::sync::Arc;

/// Options of [`run`] that only Ash itself uses.
#[derive(Clone, Default)]
pub struct ReadOptions {
    pub opts: Opts,
    /// Loads on these records instead of reading new ones.
    pub initial_data: Option<Vec<Record>>,
    pub skip_pagination: bool,
    /// Returns the records of the pages of several source records at once.
    pub return_unpaged: bool,
    /// Skips authorization, even for a query that was built with it.
    pub unsafe_no_authorize: bool,
}
impl From<Opts> for ReadOptions {
    fn from(opts: Opts) -> Self {
        ReadOptions { opts, ..Default::default() }
    }
}

/// What a read returns.
#[derive(Clone, Debug)]
pub enum ReadOutcome {
    Records(Vec<Record>),
    Page(Box<Page>),
    /// See [`ReadOptions::return_unpaged`]. Tells by lateral join source whether there are more
    /// records.
    Unpaged {
        records: Vec<Record>,
        more_by_source: HashMap<Value, bool>,
    },
}
impl ReadOutcome {
    pub fn into_records(self) -> Vec<Record> {
        match self {
            ReadOutcome::Records(records) | ReadOutcome::Unpaged { records, .. } => records,
            ReadOutcome::Page(page) => page.results,
        }
    }
}

/// Runs a read action. Also returns the query that ran, with everything that was added to it.
pub fn run(
    query: Query,
    action: Option<Arc<Action>>,
    options: impl Into<ReadOptions>,
) -> Result<(ReadOutcome, Query)> {
    let options = options.into();
    crate::process::with_stack(|| entry::run(query, action, options))
}
/// Runs a read action without pagination.
pub fn unpaginated_read(
    query: Query,
    action: Option<Arc<Action>>,
    opts: Opts,
) -> Result<Vec<Record>> {
    let options = ReadOptions { opts, skip_pagination: true, ..Default::default() };
    run(query, action, options).map(|(outcome, _)| outcome.into_records())
}
