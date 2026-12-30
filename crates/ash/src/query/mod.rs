//! Queries: the input, filters, sorts, loads and hooks of a read action.
//!
//! A query starts with a resource, and says which records to read, in which order, and what to load
//! on them. [`Query::for_read`] chooses the action, and gives it its arguments. Without it, the
//! primary read action is used. [`crate::read`], [`crate::stream`], [`crate::count`],
//! [`crate::bulk_update`] and others take a query:
//! ```
//! use ash::prelude::*;
//! use ash::sort::SortOrder;
//! # resource! {
//! #     pub Post, domain: Blog, data_layer: Ets;
//! #     attributes {
//! #         uuid_primary_key :id
//! #         attribute :title, :string, public?: true, allow_nil?: false
//! #         attribute :score, :integer, public?: true, default: 0
//! #     }
//! #     relationships { has_many :comments, Comment, public?: true }
//! #     actions {
//! #         defaults [:read, :destroy, create: :*, update: :*]
//! #         read :search {
//! #             argument :text, :string
//! #             filter expr(contains(title, ^arg(:text)))
//! #         }
//! #         action :publish_all, :integer {
//! #             argument :limit, :integer, constraints: [min: 1]
//! #             run |input, _| Ok(input.get_argument("limit"))
//! #         }
//! #     }
//! # }
//! # resource! {
//! #     pub Comment, domain: Blog, data_layer: Ets;
//! #     attributes { uuid_primary_key :id  attribute :body, :string, public?: true }
//! #     relationships { belongs_to :post, Post, public?: true }
//! #     actions { defaults [:read, create: :*] }
//! # }
//! # domain! { pub Blog; resources { resource Post  resource Comment } }
//!
//! # fn main() -> ash::Result<()> {
//! # for (title, score) in [("Hello world", 1), ("Hello", 3), ("Bye", 2)] {
//! #     let post = ash::create_input(Post, map! { title: title, score: score }, ())?;
//! #     ash::create_input(Comment, map! { body: "Nice", post_id: &post["id"] }, ())?;
//! # }
//! let query = Query::new(Post)
//!     .for_read("search", map! { text: "Hello" }, ())
//!     .filter(expr!(score > 0 and exists(comments, body == "Nice")))
//!     .sort([("score", SortOrder::Desc)])
//!     .load("comments")
//!     .limit(10);
//! let posts = ash::read(query, ())?;
//! assert_eq!(posts.iter().map(|post| post["score"].clone()).collect::<Vec<_>>(), [3.into(), 1.into()]);
//! assert_eq!(posts[0].related_list("comments").len(), 1);
//!
//! // A resource is a query for all of its records.
//! assert_eq!(ash::count(Post, ())?, 3);
//! # Ok(())
//! # }
//! ```
//!
//! Filters and sorts that come from the outside, such as the parameters of a request, belong into
//! [`Query::filter_input`] and [`Query::sort_input`]. These only allow public fields, and respect
//! the policies of everything that they refer to.
//!
//! Preparations, which are functions of a query, can add all of this and the hooks
//! [`Query::before_action`] and [`Query::after_action`].

mod aggregate;
mod api;
mod build;
mod calculation;
pub mod combination;
mod data_layer;
mod for_read;
mod inspect;
mod loading;

pub(crate) use aggregate::no_such_aggregate_field;
pub use aggregate::{Aggregate, AggregateOpts};
pub use api::{CalculateOpts, FilterOptions, QueryPart};
pub use calculation::{QueryCalculation, validate_calculation_arguments};
pub use combination::{Combination, CombinationType};
pub use data_layer::DataLayerQueryOpts;
pub(crate) use inspect::is_internal;
pub use loading::FieldKind;

use crate::changeset::{AfterAction, BeforeAction, PrivateContext};
use crate::data_layer::LockType;
use crate::error::AshError;
use crate::expr::RefField;
use crate::filter::Filter;
use crate::load::LoadStatement;
use crate::page::{PageOpts, Results};
use crate::process::with_stack;
use crate::resource::{Action, ResourceModule, ResourceRef};
use crate::sort::Sort;
use crate::temporal::AsOf;
use crate::{Atom, Domain, Map, Record, Resource, Result, Value};
use indexmap::IndexMap;
use std::collections::HashSet;
use std::sync::Arc;

/// Which hooks of a query run at the moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum QueryPhase {
    #[default]
    Preparing,
    BeforeAction,
    AfterAction,
    Executing,
}

/// See [`Query::before_action`].
pub type QueryBeforeActionFn = Arc<dyn Fn(Query) -> BeforeAction<Query> + Send + Sync>;
/// See [`Query::after_action`].
pub type QueryAfterActionFn =
    Arc<dyn Fn(&Query, Vec<Record>) -> Result<AfterAction<Vec<Record>>> + Send + Sync>;
/// See [`Query::before_transaction`].
pub type QueryBeforeTransactionFn = Arc<dyn Fn(Query) -> Result<Query> + Send + Sync>;
/// See [`Query::after_transaction`].
pub type QueryAfterTransactionFn =
    Arc<dyn Fn(&Query, Result<Vec<Record>>) -> Result<Vec<Record>> + Send + Sync>;
/// See [`Query::around_transaction`].
pub type QueryAroundTransactionFn =
    Arc<dyn Fn(Query, &mut dyn FnMut(Query) -> Result<Results>) -> Result<Results> + Send + Sync>;
/// See [`Query::authorize_results`].
pub type QueryAuthorizeResultsFn =
    Arc<dyn Fn(&Query, Vec<Record>) -> Result<Vec<Record>> + Send + Sync>;

/// See the [module documentation](self).
///
/// Methods take and return the query by value, so they can be chained. Errors are collected in
/// `errors` and make the query invalid.
pub struct Query {
    pub resource: Resource,
    pub domain: Option<Domain>,
    /// The action that the query is for, once it was built for one.
    pub action: Option<Arc<Action>>,
    /// Only matching records are read.
    pub filter: Option<Filter>,
    /// The order of the records.
    pub sort: Sort,
    /// How many sorts at the front came from [`Query::sort_input`]-like functions.
    pub sort_input_indices: Vec<usize>,
    /// Only one record is read for each combination of these fields.
    pub distinct: Option<Sort>,
    /// Which of the records is taken for `distinct`: the first in this order.
    pub distinct_sort: Sort,
    /// The number of records to read.
    pub limit: Option<usize>,
    /// How many records are skipped.
    pub offset: usize,
    /// The attributes to read. `None` for the default ones.
    pub select: Option<Vec<Atom>>,
    /// Relationships to load, each with an optional query.
    pub load: IndexMap<Atom, Option<Box<Query>>>,
    /// Loads to apply on the values of attributes and calculations.
    pub load_through: LoadThrough,
    /// Calculations to load, by the name they are stored under.
    pub calculations: IndexMap<Value, QueryCalculation>,
    /// Aggregates to load, by the name they are stored under.
    pub aggregates: IndexMap<Value, Aggregate>,
    /// The queries whose results are combined, see [`mod@combination`].
    pub combination_of: Vec<Combination>,
    /// How the data layer locks the records.
    pub lock: Option<LockType>,
    /// `Some(PageOpts::None)` when pagination is turned off explicitly.
    pub page: Option<PageOpts>,

    /// Cast arguments.
    pub arguments: IndexMap<Atom, Value>,
    /// The raw input.
    pub params: Map,
    /// Information for preparations, checks and so on. See [`Query::set_context`].
    pub context: Map,
    /// The part of the context that Ash manages: the actor, and whether to authorize, for example.
    pub private: Box<PrivateContext>,
    /// The tenant as it was given.
    pub tenant: Option<Value>,
    /// The tenant after [`crate::tenant::to_tenant`].
    pub to_tenant: Option<Value>,
    /// The time at which [temporal](crate::temporal) resources are read.
    pub as_of: Option<AsOf>,
    /// Milliseconds.
    pub timeout: Option<u64>,

    /// Everything that is wrong so far.
    pub errors: Vec<AshError>,
    /// Whether there are no errors.
    pub valid: bool,
    /// The input that has an error.
    pub invalid_keys: HashSet<Atom>,
    pub action_failed: bool,

    /// Which hooks run at the moment.
    pub phase: QueryPhase,
    /// The name of the action whose preparations and validations ran.
    pub validated_for_action: Option<Atom>,

    /// The hooks that run right before the data layer is called, in order.
    pub before_action: Vec<QueryBeforeActionFn>,
    /// The hooks that run on the records that were read, in order.
    pub after_action: Vec<QueryAfterActionFn>,
    /// The hooks that run before the transaction starts, in order.
    pub before_transaction: Vec<QueryBeforeTransactionFn>,
    /// The hooks that run after the transaction, whether it succeeded or not, in order.
    pub after_transaction: Vec<QueryAfterTransactionFn>,
    /// The hooks that run around the transaction.
    pub around_transaction: Vec<QueryAroundTransactionFn>,
    /// Checks of the records that were read.
    pub authorize_results: Vec<QueryAuthorizeResultsFn>,
}
// Queries contain others in what they load, to any depth.
impl Clone for Query {
    fn clone(&self) -> Self {
        Query {
            resource: self.resource,
            domain: self.domain,
            action: self.action.clone(),
            filter: self.filter.clone(),
            sort: self.sort.clone(),
            sort_input_indices: self.sort_input_indices.clone(),
            distinct: self.distinct.clone(),
            distinct_sort: self.distinct_sort.clone(),
            limit: self.limit,
            offset: self.offset,
            select: self.select.clone(),
            load: match self.load.is_empty() {
                true => IndexMap::new(),
                false => with_stack(|| self.load.clone()),
            },
            load_through: self.load_through.clone(),
            calculations: self.calculations.clone(),
            aggregates: self.aggregates.clone(),
            combination_of: self.combination_of.clone(),
            lock: self.lock.clone(),
            page: self.page.clone(),
            arguments: self.arguments.clone(),
            params: self.params.clone(),
            context: self.context.clone(),
            private: self.private.clone(),
            tenant: self.tenant.clone(),
            to_tenant: self.to_tenant.clone(),
            as_of: self.as_of.clone(),
            timeout: self.timeout,
            errors: self.errors.clone(),
            valid: self.valid,
            invalid_keys: self.invalid_keys.clone(),
            action_failed: self.action_failed,
            phase: self.phase,
            validated_for_action: self.validated_for_action,
            before_action: self.before_action.clone(),
            after_action: self.after_action.clone(),
            before_transaction: self.before_transaction.clone(),
            after_transaction: self.after_transaction.clone(),
            around_transaction: self.around_transaction.clone(),
            authorize_results: self.authorize_results.clone(),
        }
    }
}

/// Loads on values that are not records themselves, by the kind of field.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LoadThrough {
    pub attribute: IndexMap<Atom, LoadStatement>,
    pub calculation: IndexMap<Value, LoadStatement>,
    pub aggregate: IndexMap<Value, LoadStatement>,
}

impl std::fmt::Debug for Query {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        inspect::inspect(self, f)
    }
}
impl From<Resource> for Query {
    fn from(resource: Resource) -> Self {
        Query::new(resource)
    }
}
impl From<ResourceRef> for Query {
    fn from(resource: ResourceRef) -> Self {
        Query::new(resource.get())
    }
}
/// Lets the marker types of `resource!` be used as queries.
impl<T: ResourceModule> From<T> for Query {
    fn from(_: T) -> Self {
        Query::new(T::resource())
    }
}
