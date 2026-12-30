use crate::data_layer::LateralJoinLink;
use crate::page::PageOpts;
use crate::page::binding::Origins;
use crate::{Atom, Record, Resource, Result, Value};
use indexmap::IndexSet;
use std::collections::HashMap;
use std::sync::Arc;

/// The source of a relationship that is read once per source record.
#[derive(Clone, Debug)]
pub struct LateralJoin {
    pub root_data: Vec<Record>,
    /// The steps from the source records to the destination.
    pub path: Vec<LateralJoinLink>,
}

/// What a running read keeps on its query.
#[derive(Clone, Default, Debug)]
pub struct ReadState {
    /// The resources that `parent(..)` refers to, innermost first. See
    /// [`parent_stack`](super::parent_stack), which includes the source of a lateral join.
    pub parent_stack: Vec<Resource>,
    pub lateral_join: Option<Arc<LateralJoin>>,
    /// The result to use instead of running the query ([`Query::set_result`](crate::Query)).
    pub result: Option<Result<Vec<Record>>>,
    /// The calculations that each calculation needs to run first.
    pub calculation_dependencies: HashMap<Value, IndexSet<Value>>,
    /// Attributes that are only selected because a calculation needs them.
    pub depended_on_fields: Vec<Atom>,
    /// The most records that the page can have.
    pub page_size: Option<usize>,
    /// Whether there is another page.
    pub more: Option<bool>,
    /// The same for each source record of a lateral join.
    pub more_by_source: Option<Arc<HashMap<Value, bool>>>,
    /// The page to read, when the data layer implements keysets.
    pub keyset_opts: Option<PageOpts>,
    /// Whether the sort was reversed, to read the page before a keyset.
    pub reversed: bool,
    /// What the sort was before it was resolved and authorized, for keysets.
    pub(crate) sort_origins: Origins,
    pub bypass_max_page_size: bool,
    pub streaming_by_keyset: bool,
    /// The sort values that a stream continues after.
    pub stream_position: Option<Vec<Value>>,
    /// The sort values of the last record that was read for a stream. Hooks and checks may have left
    /// it out of the batch.
    pub last_position: Option<Vec<Value>>,
    /// For the query of a relationship: only load what is not loaded yet.
    pub lazy: bool,
    pub reuse_values: bool,
    /// Embedded records only have their forbidden fields removed at the end of the read of the
    /// record that contains them.
    pub cleaning_up_field_auth: bool,
    /// The actor that the query was authorized for before it is read without authorization. What is
    /// hidden from the actor also is when only a calculation needs it.
    pub hides_dependencies_from: Option<Value>,
}
