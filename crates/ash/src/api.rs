//! The functions of the `Ash` module: running actions.

use crate::actions::aggregate::Requested;
use crate::actions::bulk::Delivery;
use crate::actions::helpers::pin_temporal_now;
use crate::actions::read::{DataLayerRead, requests};
use crate::actions::update::strategy::Request;
use crate::actions::writing::action_to_run;
use crate::can::{CanCheck, CanOutcome, Checkable, FieldsSubject};
use crate::data_layer::{self, Feature, TransactionReason};
use crate::error::{to_error_class, to_returned_error};
use crate::expr::EvalOpts;
use crate::load::LoadStatement;
use crate::notifier::Notification;
use crate::page::{Page, PageRequest, Results};
use crate::process::with_stack;
use crate::query::Aggregate;
use crate::resource::{Action, ActionType, AggregateKind, BulkStrategy};
use crate::{
    ActionInput, AshError, Atom, BulkResult, BulkStream, Changeset, Domain, ErrorKind, Expr,
    Filter, Map, Opts, Query, Record, Resource, ResourceModule, Result, Value, atom,
};
use std::sync::Arc;

// ---------------------------------------------------------------------------------- Reading

/// Runs a read action. Returns a page when the action is paginated.
pub fn read(query: impl Into<Query>, opts: impl Into<Opts>) -> Result<Results> {
    read_returning_query(query, opts).map(|(results, _)| results)
}
/// [`read`] that also returns the query that ran, with everything that the action, its hooks and
/// policies added to it.
pub fn read_returning_query(
    query: impl Into<Query>,
    opts: impl Into<Opts>,
) -> Result<(Results, Query)> {
    requests::read(query.into(), opts.into()).map_err(to_returned_error)
}
/// Reads every record that matches a query, even if the action is paginated: pages do not have to be
/// asked for, page options of the query are ignored, and so is the default limit of the action. A
/// limit of the query still applies.
///
/// Do not use this on behalf of a client. An action that requires pagination says that it should not
/// be read at once.
pub fn unpaginated_read(query: impl Into<Query>, opts: impl Into<Opts>) -> Result<Vec<Record>> {
    requests::unpaginated(query.into(), opts.into()).map_err(to_returned_error)
}
/// Prepares and authorizes a read, without running it. The result has the query for the data layer,
/// and functions to run it and to load what the data layer does not on its results.
pub fn data_layer_query(query: impl Into<Query>, opts: impl Into<Opts>) -> Result<DataLayerRead> {
    requests::data_layer_query(query.into(), opts.into()).map_err(to_returned_error)
}
/// Reads a single record. Fails when there is more than one.
pub fn read_one(query: impl Into<Query>, opts: impl Into<Opts>) -> Result<Option<Record>> {
    requests::read_one(query.into(), opts.into()).map_err(to_returned_error)
}
/// Reads the first record.
pub fn read_first(query: impl Into<Query>, opts: impl Into<Opts>) -> Result<Option<Record>> {
    requests::read_one(Into::<Query>::into(query).limit(1), opts.into()).map_err(to_returned_error)
}
/// Gets a record by primary key or identity: a single value, or a map of fields. Fails with a
/// `NotFound` error when there is none; see [`get_optional`].
pub fn get(
    resource: impl Into<Resource>,
    id: impl Into<Value>,
    opts: impl Into<Opts>,
) -> Result<Record> {
    let resource = resource.into();
    let mut opts = opts.into();
    opts.not_found_error = Some(true);
    requests::get(resource, id.into(), opts)
        .and_then(|record| record.ok_or_else(|| AshError::new(ErrorKind::NotFound)))
        .map_err(to_returned_error)
}
/// [`get`] that returns `None` when there is no such record.
pub fn get_optional(
    resource: impl Into<Resource>,
    id: impl Into<Value>,
    opts: impl Into<Opts>,
) -> Result<Option<Record>> {
    let mut opts = opts.into();
    opts.not_found_error = Some(false);
    requests::get(resource.into(), id.into(), opts).map_err(to_returned_error)
}
/// Reads a record again, by its primary key. Fails with a `NotFound` error when it is gone; see
/// [`reload_optional`].
pub fn reload(record: &Record, opts: impl Into<Opts>) -> Result<Record> {
    let mut opts = opts.into();
    opts.not_found_error = Some(true);
    requests::reload(record, opts)
        .and_then(|record| record.ok_or_else(|| AshError::new(ErrorKind::NotFound)))
        .map_err(to_returned_error)
}
/// [`reload`] that returns `None` when the record is gone.
pub fn reload_optional(record: &Record, opts: impl Into<Opts>) -> Result<Option<Record>> {
    let mut opts = opts.into();
    opts.not_found_error = Some(false);
    requests::reload(record, opts).map_err(to_returned_error)
}
/// Reads all records in batches, on demand.
pub fn stream(
    query: impl Into<Query>,
    opts: impl Into<Opts>,
) -> Result<Box<dyn Iterator<Item = Result<Record>> + Send>> {
    let (query, opts) = (query.into(), opts.into());
    let domain =
        requests::domain_of(query.resource, query.domain, &opts).map_err(to_returned_error)?;
    let records =
        crate::actions::read::stream::run(Some(domain), query, opts).map_err(to_returned_error)?;
    Ok(records)
}
/// Gets another page relative to a page.
pub fn page(page: &Page, request: PageRequest) -> Result<Page> {
    requests::page(page, request).map_err(to_returned_error)
}

/// Data that can be loaded on: a record, records, a page or results.
pub trait Loadable: Sized {
    /// Replaces the records with the ones that `f` returns for them.
    fn load_with(self, f: &mut dyn FnMut(Vec<Record>) -> Result<Vec<Record>>) -> Result<Self>;
}
impl Loadable for Record {
    fn load_with(self, f: &mut dyn FnMut(Vec<Record>) -> Result<Vec<Record>>) -> Result<Self> {
        f(vec![self])?.pop().ok_or_else(|| crate::AshError::framework("loading lost the record"))
    }
}
impl Loadable for Option<Record> {
    fn load_with(self, f: &mut dyn FnMut(Vec<Record>) -> Result<Vec<Record>>) -> Result<Self> {
        self.map(|r| r.load_with(f)).transpose()
    }
}
impl Loadable for Vec<Record> {
    fn load_with(self, f: &mut dyn FnMut(Vec<Record>) -> Result<Vec<Record>>) -> Result<Self> {
        if self.is_empty() { Ok(self) } else { f(self) }
    }
}
impl Loadable for Results {
    fn load_with(self, f: &mut dyn FnMut(Vec<Record>) -> Result<Vec<Record>>) -> Result<Self> {
        self.map_records(|records| records.load_with(f))
    }
}
impl Loadable for Page {
    fn load_with(mut self, f: &mut dyn FnMut(Vec<Record>) -> Result<Vec<Record>>) -> Result<Self> {
        self.results = std::mem::take(&mut self.results).load_with(f)?;
        Ok(self)
    }
}
/// Loads relationships, calculations, aggregates or attributes on data. The statement can also be
/// a [`Query`], see [`load_query`].
pub fn load<T: Loadable>(
    data: T,
    load: impl Into<LoadStatement>,
    opts: impl Into<Opts>,
) -> Result<T> {
    let (load, opts) = (requests::Load::Statement(load.into()), opts.into());
    data.load_with(&mut |records| requests::load(records, &load, &opts).map_err(to_returned_error))
}
/// Loads everything a query loads on data.
pub fn load_query<T: Loadable>(data: T, query: Query, opts: impl Into<Opts>) -> Result<T> {
    let (load, opts) = (requests::Load::Query(Box::new(query)), opts.into());
    data.load_with(&mut |records| requests::load(records, &load, &opts).map_err(to_returned_error))
}

// ---------------------------------------------------------------------------------- Aggregating

/// Computes named aggregates over the records of a query.
pub fn aggregate(
    query: impl Into<Query>,
    aggregates: Vec<(Atom, AggregateKind, crate::query::AggregateOpts)>,
    opts: impl Into<Opts>,
) -> Result<Map> {
    let requested =
        aggregates.into_iter().map(|(name, kind, opts)| Requested::Named(name, kind, opts));
    run_aggregates(query.into(), requested.collect(), opts.into())
}
#[doc(hidden)]
pub fn aggregate_structs(query: Query, aggregates: Vec<Aggregate>, opts: Opts) -> Result<Map> {
    run_aggregates(query, aggregates.into_iter().map(Requested::Aggregate).collect(), opts)
}
fn run_aggregates(query: Query, aggregates: Vec<Requested>, opts: Opts) -> Result<Map> {
    requests::domain_of(query.resource, query.domain, &opts)
        .and_then(|domain| crate::actions::aggregate::run(domain, query, aggregates, opts))
        .map_err(to_returned_error)
}
fn aggregate_one(
    query: impl Into<Query>,
    kind: AggregateKind,
    field: Option<&str>,
    opts: impl Into<Opts>,
) -> Result<Value> {
    let name = Atom::new(kind.as_str());
    let mut opts = opts.into();
    let field = field.map(Atom::new).or(opts.field.take());
    let agg_opts = crate::query::AggregateOpts {
        field: field.map(crate::expr::RefField::Name),
        uniq: opts.uniq.take() == Some(true),
        include_nil: opts.include_nil.take() == Some(true),
        default: opts.default_value.take(),
        ..Default::default()
    };
    let mut map = aggregate(query, vec![(name, kind, agg_opts)], opts)?;
    Ok(map.remove_name(name).unwrap_or(Value::Nil))
}
/// The number of records, or of the values of the `field` option.
pub fn count(query: impl Into<Query>, opts: impl Into<Opts>) -> Result<usize> {
    let value = aggregate_one(query, AggregateKind::Count, None, opts)?;
    <usize as crate::FromValue>::from_value(value)
}
/// Whether there is any record.
pub fn exists(query: impl Into<Query>, opts: impl Into<Opts>) -> Result<bool> {
    Ok(aggregate_one(query, AggregateKind::Exists, None, opts)?.is_truthy())
}
/// The value of a field of the first record.
pub fn first(query: impl Into<Query>, field: &str, opts: impl Into<Opts>) -> Result<Value> {
    requests::first(query.into(), field, opts.into()).map_err(to_returned_error)
}
/// The sum of a field. `nil` when there are no values.
pub fn sum(query: impl Into<Query>, field: &str, opts: impl Into<Opts>) -> Result<Value> {
    aggregate_one(query, AggregateKind::Sum, Some(field), opts)
}
/// The values of a field, without `nil` unless the `include_nil` option is set.
pub fn list(query: impl Into<Query>, field: &str, opts: impl Into<Opts>) -> Result<Vec<Value>> {
    requests::list(query.into(), field, opts.into()).map_err(to_returned_error)
}
/// The largest value of a field.
pub fn max(query: impl Into<Query>, field: &str, opts: impl Into<Opts>) -> Result<Value> {
    aggregate_one(query, AggregateKind::Max, Some(field), opts)
}
/// The smallest value of a field.
pub fn min(query: impl Into<Query>, field: &str, opts: impl Into<Opts>) -> Result<Value> {
    aggregate_one(query, AggregateKind::Min, Some(field), opts)
}
/// The average of a field.
pub fn avg(query: impl Into<Query>, field: &str, opts: impl Into<Opts>) -> Result<Value> {
    aggregate_one(query, AggregateKind::Avg, Some(field), opts)
}

// ---------------------------------------------------------------------------------- Calculating

/// What [`calculate`] evaluates a calculation for: a resource, or one of its records.
#[derive(Clone, Debug)]
pub enum CalculationSubject {
    Resource(Resource),
    Record(Box<Record>),
}
impl From<Resource> for CalculationSubject {
    fn from(value: Resource) -> Self {
        CalculationSubject::Resource(value)
    }
}
impl<T: ResourceModule> From<T> for CalculationSubject {
    fn from(_: T) -> Self {
        CalculationSubject::Resource(T::resource())
    }
}
impl From<Record> for CalculationSubject {
    fn from(value: Record) -> Self {
        CalculationSubject::Record(Box::new(value))
    }
}
impl From<&Record> for CalculationSubject {
    fn from(value: &Record) -> Self {
        value.clone().into()
    }
}
/// Evaluates a calculation of a resource on its own. The values that it refers to come from a
/// record, and the options `args` and `refs`.
pub fn calculate(
    subject: impl Into<CalculationSubject>,
    calculation: impl Into<Atom>,
    opts: impl Into<Opts>,
) -> Result<Value> {
    let mut opts = opts.into();
    let resource = match subject.into() {
        CalculationSubject::Resource(resource) => resource,
        CalculationSubject::Record(record) => {
            let resource = record.resource;
            opts.record = Some(record);
            resource
        }
    };
    crate::actions::read::calculations::calculate(resource, calculation.into(), opts)
        .map_err(to_returned_error)
}
/// Evaluates an expression in memory (`Ash.Expr.eval/2`).
pub fn eval(expr: &Expr, opts: &EvalOpts) -> Result<Value> {
    match crate::expr::eval(expr, opts)? {
        crate::expr::function::Evaluated::Known(value) => Ok(value),
        crate::expr::function::Evaluated::Unknown => {
            Err(crate::AshError::framework(format!("could not evaluate `{expr:?}`")))
        }
    }
}

// ---------------------------------------------------------------------------------- Writing

/// Runs a create action.
pub fn create(changeset: impl Into<Changeset>, opts: impl Into<Opts>) -> Result<Record> {
    create_returning_notifications(changeset, opts).map(|(record, _)| record)
}
/// Builds a changeset for the primary create action, or the `action` option, and runs it.
pub fn create_input(
    resource: impl Into<Resource>,
    input: impl Into<Map>,
    opts: impl Into<Opts>,
) -> Result<Record> {
    let opts = opts.into().params(input);
    create(Changeset::new(resource.into()), opts)
}
/// [`create`] that returns notifications instead of sending them, when `return_notifications` is
/// set.
pub fn create_returning_notifications(
    changeset: impl Into<Changeset>,
    opts: impl Into<Opts>,
) -> Result<(Record, Vec<Notification>)> {
    let write = Write::new(changeset.into(), opts.into(), ActionType::Create)?;
    with_stack(|| crate::actions::create::run(write.changeset, &write.action, write.opts))
        .map_err(to_returned_error)
}
/// Runs an update action.
pub fn update(changeset: impl Into<Changeset>, opts: impl Into<Opts>) -> Result<Record> {
    update_returning_notifications(changeset, opts).map(|(record, _)| record)
}
/// Builds a changeset for the primary update action, or the `action` option, and runs it.
pub fn update_input(
    record: &Record,
    input: impl Into<Map>,
    opts: impl Into<Opts>,
) -> Result<Record> {
    let opts = opts.into().params(input);
    update(Changeset::new(record), opts)
}
/// [`update`] that returns notifications instead of sending them, when `return_notifications` is set.
pub fn update_returning_notifications(
    changeset: impl Into<Changeset>,
    opts: impl Into<Opts>,
) -> Result<(Record, Vec<Notification>)> {
    let write = Write::new(changeset.into(), opts.into(), ActionType::Update)?;
    with_stack(|| crate::actions::update::run(write.changeset, &write.action, write.opts))
        .map_err(to_returned_error)
}
/// Runs a destroy action. Returns the record when `return_destroyed` is set.
pub fn destroy(changeset: impl Into<Changeset>, opts: impl Into<Opts>) -> Result<Option<Record>> {
    destroy_returning_notifications(changeset, opts).map(|(record, _)| record)
}
/// [`destroy`] that returns notifications instead of sending them, when `return_notifications` is
/// set.
pub fn destroy_returning_notifications(
    changeset: impl Into<Changeset>,
    opts: impl Into<Opts>,
) -> Result<(Option<Record>, Vec<Notification>)> {
    let write = Write::new(changeset.into(), opts.into(), ActionType::Destroy)?;
    let return_destroyed = Opts::is_true(write.opts.return_destroyed);
    let (record, notifications) =
        with_stack(|| crate::actions::destroy::run(write.changeset, &write.action, write.opts))
            .map_err(to_returned_error)?;
    Ok((return_destroyed.then_some(record), notifications))
}

/// A changeset that is ready to run, and how.
struct Write {
    changeset: Changeset,
    action: Arc<Action>,
    opts: Opts,
}
impl Write {
    fn new(mut changeset: Changeset, mut opts: Opts, type_: ActionType) -> Result<Self> {
        let resource = changeset.resource;
        opts = opts.apply_scope();
        // Only bulk actions have this option. Changesets have a select statement of their own.
        opts.select = None;
        if opts.tenant.is_none() && type_ != ActionType::Create {
            let data = changeset.data_record();
            opts.tenant = data
                .and_then(|record| record.get_metadata(atom!("tenant")))
                .filter(|tenant| !tenant.is_nil())
                .cloned();
        }
        let params = opts.params.take().unwrap_or_default();
        if changeset.validated_for_action.is_none() {
            let action = action_to_run(resource, opts.action, changeset.action.as_ref(), type_)
                .map_err(to_returned_error)?;
            changeset = Changeset::for_action(changeset, action.name, params, opts.clone());
        } else if !params.is_empty() {
            return Err(AshError::framework(
                "params should not be provided for a changeset\nthat has already been validated for an action\n",
            ));
        }
        check_as_of(&changeset, &opts).map_err(to_returned_error)?;
        changeset.domain = changeset.domain.or(opts.domain).or_else(|| resource.domain());
        if let Some(domain) = changeset.domain {
            check_accepted(domain, resource).map_err(to_returned_error)?;
        }
        let action = action_to_run(resource, opts.action, changeset.action.as_ref(), type_)
            .map_err(to_returned_error)?;
        Ok(Write { changeset, action, opts })
    }
}
fn check_accepted(domain: Domain, resource: Resource) -> Result<()> {
    if domain.accepts(resource) {
        return Ok(());
    }
    Err(AshError::new(ErrorKind::ResourceNotAllowed).resource(resource).with("domain", domain))
}
/// A changeset holds its `as_of` once it was built for an action; an option may repeat it, but not
/// change it.
fn check_as_of(changeset: &Changeset, opts: &Opts) -> Result<()> {
    let (Some(given), Some(action)) = (&opts.as_of, changeset.validated_for_action) else {
        return Ok(());
    };
    let cast = Changeset::new(changeset.resource).as_of(given.clone());
    if let Some(error) = cast.to_error() {
        return Err(error);
    }
    if cast.as_of == changeset.as_of {
        return Ok(());
    }
    Err(AshError::new(ErrorKind::OptionAlreadySet)
        .resource(changeset.resource)
        .with("action", action)
        .with("option", atom!("as_of"))
        .with("given", Value::from(given.clone()))
        .with("set", changeset.as_of.clone().map(Value::from)))
}
/// An update or destroy that starts from a record.
impl From<&Record> for Changeset {
    fn from(record: &Record) -> Self {
        Changeset::new(record)
    }
}
impl From<Record> for Changeset {
    fn from(record: Record) -> Self {
        Changeset::new(record)
    }
}
/// Runs a generic action.
pub fn run_action(input: ActionInput, opts: impl Into<Opts>) -> Result<Value> {
    let opts = opts.into();
    requests::domain_of(input.resource, input.domain, &opts)
        .and_then(|domain| crate::actions::generic::run(domain, input, opts))
        .map_err(to_returned_error)
}

/// The records of a bulk update or destroy.
pub enum BulkTarget {
    /// Everything that a query finds.
    Query(Box<Query>),
    /// Records of the same resource.
    Records(Vec<Record>),
    /// Primary keys or identities, for the `resource` option.
    Identifiers(Vec<Value>),
    /// Records that are read while the action runs. Needs the `resource` option.
    Stream(Box<dyn Iterator<Item = Record> + Send>),
}
impl From<Query> for BulkTarget {
    fn from(value: Query) -> Self {
        BulkTarget::Query(Box::new(value))
    }
}
impl From<Resource> for BulkTarget {
    fn from(value: Resource) -> Self {
        BulkTarget::Query(Box::new(Query::from(value)))
    }
}
impl<T: ResourceModule> From<T> for BulkTarget {
    fn from(_: T) -> Self {
        T::resource().into()
    }
}
impl From<Vec<Record>> for BulkTarget {
    fn from(value: Vec<Record>) -> Self {
        BulkTarget::Records(value)
    }
}
impl From<Record> for BulkTarget {
    fn from(value: Record) -> Self {
        BulkTarget::Records(vec![value])
    }
}
/// Creates many records. The status of the result tells whether it worked.
pub fn bulk_create(
    inputs: impl IntoIterator<Item = impl Into<Map>>,
    resource: impl Into<Resource>,
    action: impl Into<Atom>,
    opts: impl Into<Opts>,
) -> BulkResult {
    let (resource, opts) = (resource.into(), opts.into());
    let mut inputs = inputs.into_iter().map(Into::into).peekable();
    let (domain, action) =
        match BulkResult::prepare(resource, Some(action.into()), &opts, ActionType::Create) {
            Ok(prepared) => prepared,
            Err(error) => return crate::actions::bulk::failure(error),
        };
    if inputs.peek().is_none() {
        return BulkResult::nothing(&opts);
    }
    let opts = pin_temporal_now(opts, resource);
    with_stack(|| crate::actions::create::bulk::run(domain, resource, action, inputs, opts))
}
/// Creates many records while the results are read, for input that is too large to wait for it. See
/// [`BulkStream`].
///
/// ```
/// use ash::prelude::*;
/// use ash::resource::change::BatchItem;
/// # resource! {
/// #     pub Post, domain: Blog, data_layer: Ets;
/// #     attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
/// #     actions { defaults [:read, :destroy, create: :*, update: :*] }
/// # }
/// # domain! {
/// #     pub Blog;
/// #     resources { resource Post { define :list_posts, action: :read } }
/// # }
///
/// # fn main() -> ash::Result<()> {
/// let rows = (0..10_000).map(|i| map! { title: format!("Post {i}") });
/// let created = ash::bulk_create_stream(rows, Post, "create", opts! { return_records: true })?;
/// let mut count = 0;
/// for item in created {
///     match item {
///         BatchItem::Ok(record) => count += usize::from(!record["title"].is_nil()),
///         BatchItem::Error(error) => return Err(error),
///         BatchItem::Notification(_) => {}
///     }
/// }
/// assert_eq!(count, 10_000);
/// # Ok(())
/// # }
/// ```
pub fn bulk_create_stream<'a>(
    inputs: impl IntoIterator<Item = impl Into<Map> + 'a, IntoIter: Send + 'a>,
    resource: impl Into<Resource>,
    action: impl Into<Atom>,
    opts: impl Into<Opts>,
) -> Result<BulkStream<'a>> {
    let (resource, opts) = (resource.into(), opts.into());
    let inputs = inputs.into_iter().map(Into::into);
    let stream = || {
        let opts = crate::actions::bulk::stream_options(opts)?;
        let (domain, action) =
            BulkResult::prepare(resource, Some(action.into()), &opts, ActionType::Create)?;
        let opts = pin_temporal_now(opts, resource);
        crate::actions::create::bulk::stream(domain, resource, action, inputs, opts)
    };
    stream().map_err(to_returned_error)
}
/// Applies the same input to many records.
pub fn bulk_update(
    target: impl Into<BulkTarget>,
    action: impl Into<Atom>,
    input: impl Into<Map>,
    opts: impl Into<Opts>,
) -> BulkResult {
    bulk_write(target.into(), action.into(), input.into(), opts.into(), ActionType::Update)
}
/// Updates many records while the results are read. The atomic strategy updates everything right
/// away. See [`BulkStream`].
pub fn bulk_update_stream(
    target: impl Into<BulkTarget>,
    action: impl Into<Atom>,
    input: impl Into<Map>,
    opts: impl Into<Opts>,
) -> Result<BulkStream<'static>> {
    bulk_stream(target.into(), action.into(), input.into(), opts.into(), ActionType::Update)
}
/// Destroys many records.
pub fn bulk_destroy(
    target: impl Into<BulkTarget>,
    action: impl Into<Atom>,
    input: impl Into<Map>,
    opts: impl Into<Opts>,
) -> BulkResult {
    bulk_write(target.into(), action.into(), input.into(), opts.into(), ActionType::Destroy)
}
/// Destroys many records while the results are read. The atomic strategy destroys everything right
/// away. See [`BulkStream`].
pub fn bulk_destroy_stream(
    target: impl Into<BulkTarget>,
    action: impl Into<Atom>,
    input: impl Into<Map>,
    opts: impl Into<Opts>,
) -> Result<BulkStream<'static>> {
    bulk_stream(target.into(), action.into(), input.into(), opts.into(), ActionType::Destroy)
}
fn bulk_write(
    target: BulkTarget,
    action: Atom,
    input: Map,
    opts: Opts,
    type_: ActionType,
) -> BulkResult {
    if target.is_empty() {
        return BulkResult::nothing(&opts);
    }
    let result = with_stack(|| bulk_request(target, action, input, opts, type_));
    result.unwrap_or_else(|error| crate::actions::bulk::failure(to_error_class(error)))
}
fn bulk_stream(
    target: BulkTarget,
    action: Atom,
    input: Map,
    opts: Opts,
    type_: ActionType,
) -> Result<BulkStream<'static>> {
    let opts = crate::actions::bulk::stream_options(opts).map_err(to_returned_error)?;
    if target.is_empty() {
        return Ok(Delivery::done(BulkResult::nothing(&opts)));
    }
    bulk_request(target, action, input, opts, type_).map_err(to_returned_error)
}
fn bulk_request<T: Delivery>(
    target: BulkTarget,
    action: Atom,
    input: Map,
    mut opts: Opts,
    type_: ActionType,
) -> Result<T> {
    opts.notify.get_or_insert(false);
    opts.strategy.get_or_insert_with(|| vec![BulkStrategy::Atomic]);
    let known = match &target {
        BulkTarget::Query(query) => Some(query.resource),
        BulkTarget::Records(records) => records.first().map(|record| record.resource),
        BulkTarget::Identifiers(_) | BulkTarget::Stream(_) => None,
    };
    let resource = opts.resource.or(known).ok_or_else(|| {
        AshError::framework(
            "Could not determine resource for bulk action. Please provide the `resource` option if providing a stream of inputs.",
        )
    })?;
    if let BulkTarget::Query(query) = &target {
        opts.domain = opts.domain.or(query.domain);
    }
    let (domain, action) = BulkResult::prepare(resource, Some(action), &opts, type_)?;
    let opts = pin_temporal_now(opts, resource);
    let request = Request::new(domain, resource, action, input, opts);
    match target {
        BulkTarget::Query(query) => request.query(*query),
        BulkTarget::Records(records) => request.list(records.into_iter()),
        BulkTarget::Stream(records) => request.list(records),
        BulkTarget::Identifiers(ids) => {
            let filters: Vec<Filter> = ids
                .iter()
                .map(|id| Filter::for_primary_key(resource, id))
                .collect::<Result<_>>()?;
            let any = filters.into_iter().filter_map(|filter| filter.expression);
            let filter = any.reduce(Expr::or).unwrap_or(Expr::Value(Value::Bool(false)));
            request.query(Query::new(resource).filter(filter))
        }
    }
}
impl BulkTarget {
    /// Whether it is known that there is nothing to do.
    fn is_empty(&self) -> bool {
        match self {
            BulkTarget::Records(records) => records.is_empty(),
            BulkTarget::Identifiers(ids) => ids.is_empty(),
            BulkTarget::Query(_) | BulkTarget::Stream(_) => false,
        }
    }
}
impl BulkResult {
    /// The result of an action without any input.
    fn nothing(opts: &Opts) -> BulkResult {
        BulkResult {
            errors: Some(vec![]),
            records: Opts::is_true(opts.return_records).then(Vec::new),
            notifications: Opts::is_true(opts.return_notifications).then(Vec::new),
            ..BulkResult::success()
        }
    }
    /// Finds the domain and the action to run.
    fn prepare(
        resource: Resource,
        action: Option<Atom>,
        opts: &Opts,
        type_: ActionType,
    ) -> Result<(Domain, Arc<Action>)> {
        let domain = resource
            .domain()
            .or(opts.domain)
            .or_else(|| crate::actions::helpers::maybe_embedded_domain(resource))
            .ok_or_else(|| {
                to_error_class(AshError::framework(format!(
                    "Could not determine domain for {resource:?}. Please specify the `:domain` option."
                )))
            })?;
        check_accepted(domain, resource).map_err(to_returned_error)?;
        let action = action_to_run(resource, action, None, type_).map_err(to_returned_error)?;
        Ok((domain, action))
    }
}
/// Updates many records, each with its own input. The first part of each item is a record, a
/// primary key, or a map that identifies a record.
pub fn update_many(
    inputs: impl IntoIterator<Item = (impl Into<Value>, impl Into<Map>)>,
    resource: impl Into<Resource>,
    action: impl Into<Atom>,
    opts: impl Into<Opts>,
) -> BulkResult {
    let (resource, opts) = (resource.into(), opts.into());
    let mut inputs =
        inputs.into_iter().map(|(target, input)| (target.into(), input.into())).peekable();
    let (domain, action) =
        match BulkResult::prepare(resource, Some(action.into()), &opts, ActionType::Update) {
            Ok(prepared) => prepared,
            Err(error) => return crate::actions::bulk::failure(error),
        };
    if inputs.peek().is_none() {
        return BulkResult::nothing(&opts);
    }
    let opts = pin_temporal_now(opts, resource);
    with_stack(|| crate::actions::update::many::run(domain, resource, action, inputs, opts))
}

/// Runs a function in a transaction of the given resources. An error rolls back. The notifications
/// of the actions in it are sent when it succeeded, or when nothing can be rolled back because the
/// data layers have no transactions.
///
/// Resources of several data layers have several transactions. The first resource has the outermost one,
/// which is committed last. If that fails, the others are committed already, so what they wrote stays. A
/// resource whose commit can fail, because it is in a database, should therefore not come first when
/// others are in memory.
pub fn transact<T>(resources: &[Resource], f: impl FnMut() -> Result<T>) -> Result<T> {
    transact_with(resources, (), f).map(|(value, _)| value)
}
/// [`transact`] with the options `timeout`, `tenant` and `return_notifications`.
pub fn transact_with<T>(
    resources: &[Resource],
    opts: impl Into<Opts>,
    f: impl FnMut() -> Result<T>,
) -> Result<(T, Vec<Notification>)> {
    let opts = opts.into();
    let reason = TransactionReason { tenant: opts.tenant.clone(), ..TransactionReason::custom() };
    crate::notifier::transaction::around_transaction(
        Opts::is_true(opts.return_notifications),
        resources.iter().any(|resource| data_layer::can(*resource, Feature::Transact)),
        || {
            let rollback_on_error = Some(true);
            data_layer::transaction_with(resources, opts.timeout, &reason, rollback_on_error, f)
        },
    )
}

// ---------------------------------------------------------------------------------- Authorizing

/// Whether an actor may run an action. The subject is a query, changeset or action input, or
/// `(resource or record, action)`. When it depends on data, the answer is the `maybe_is` option,
/// `true` by default. With the `scope` option, a `nil` actor stands for the actor of the scope.
pub fn can(
    subject: impl Into<Checkable>,
    actor: impl Into<Value>,
    opts: impl Into<Opts>,
) -> Result<bool> {
    crate::can::can(subject.into(), actor.into(), opts.into())
}
/// [`can`] with the details: the subject to run instead with the `alter_source` option, or the
/// error with `return_forbidden_error`.
pub fn can_outcome(
    subject: impl Into<Checkable>,
    actor: impl Into<Value>,
    opts: impl Into<Opts>,
) -> Result<CanOutcome> {
    crate::can::can_outcome(subject.into(), actor.into(), opts.into())
}
/// Whether an actor may run all of the actions. Options of a single check are given with
/// [`CanCheck::with_opts`].
///
/// ```
/// use ash::can::Checkable;
/// use ash::prelude::*;
/// # resource! {
/// #     pub Post, domain: Blog, data_layer: Ets;
/// #     attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
/// #     actions { defaults [:read, :destroy, create: :*, update: :*] }
/// # }
/// # domain! {
/// #     pub Blog;
/// #     resources { resource Post { define :list_posts, action: :read } }
/// # }
///
/// # fn main() -> ash::Result<()> {
/// # let user = Value::Nil;
/// let post = ash::create_input(Post, map! { title: "Hello" }, ())?;
/// let checks = [Checkable::from((Post, "read")), (&post, "update").into()];
/// assert!(ash::can_do_all(checks, user, ())?);
/// # Ok(())
/// # }
/// ```
pub fn can_do_all(
    checks: impl IntoIterator<Item = impl Into<CanCheck>>,
    actor: impl Into<Value>,
    opts: impl Into<Opts>,
) -> Result<bool> {
    let checks = checks.into_iter().map(Into::into).collect();
    crate::can::can_do_all(checks, actor.into(), opts.into())
}
/// The answer for each of the actions, in order. `None` when it depends on data.
pub fn can_do_each(
    checks: impl IntoIterator<Item = impl Into<CanCheck>>,
    actor: impl Into<Value>,
    opts: impl Into<Opts>,
) -> Result<Vec<Option<bool>>> {
    let checks = checks.into_iter().map(Into::into).collect();
    crate::can::can_do_each(checks, actor.into(), opts.into())
}
/// Whether an actor can see all of the fields, according to the field policies. The subject is a
/// resource, or anything that can be given to [`can`].
///
/// Fields that are only visible on some records count as visible, unless `filter_is: false` is
/// given, or the record in question as `data`.
pub fn can_see_fields(
    subject: impl Into<FieldsSubject>,
    actor: impl Into<Value>,
    fields: &[&str],
    opts: impl Into<Opts>,
) -> Result<bool> {
    Ok(visible_fields(subject, actor, fields, opts)?.into_iter().all(|(_, visible)| visible))
}
/// Which of the fields an actor can see. See [`can_see_fields`].
pub fn visible_fields(
    subject: impl Into<FieldsSubject>,
    actor: impl Into<Value>,
    fields: &[&str],
    opts: impl Into<Opts>,
) -> Result<Vec<(Atom, bool)>> {
    let fields: Vec<Atom> = fields.iter().map(|field| Atom::new(field)).collect();
    crate::can::visible_fields(subject.into(), &fields, actor.into(), opts.into())
}
