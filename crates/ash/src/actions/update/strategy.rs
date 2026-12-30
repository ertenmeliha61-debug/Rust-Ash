//! Choosing how a bulk update or destroy runs.
//!
//! * `atomic`: a single statement for all records of a query.
//! * `atomic_batches`: a statement for each batch of records, found by their primary keys.
//! * `stream`: the records are read, and written one by one.

use super::{atomic, bulk as streaming};
use crate::actions::bulk::{
    self, Batches, Bulk, Collected, DEFAULT_BATCH_SIZE, Delivery, Kind, failure, results,
};
use crate::actions::read::stream::{RecordStream, stream_strategy};
use crate::actions::{helpers, read};
use crate::data_layer::{self, Feature, can};
use crate::error::to_error_class;
use crate::opts::{BulkTransaction, StreamStrategy};
use crate::resource::{Action, ActionType, BulkStrategy, Resource};
use crate::sort::SortInput;
use crate::types::Atomic;
use crate::{
    AshError, Atom, BulkResult, Changeset, Domain, ErrorKind, Expr, Map, Opts, Query, Record,
    Result, Value, map,
};
use std::collections::HashMap;
use std::sync::Arc;

/// The input and options of a bulk update or destroy.
#[derive(Clone)]
pub(crate) struct Request {
    pub domain: Domain,
    pub resource: Resource,
    pub action: Arc<Action>,
    pub input: Map,
    pub opts: Opts,
    /// Use this changeset instead of building one.
    pub atomic_changeset: Option<Box<Changeset>>,
    /// Why a single atomic statement is not possible, when that is already known.
    pub not_atomic_reason: Option<String>,
    /// The sort of the query that the records come from.
    pub query_sort: Option<SortInput>,
}
impl Request {
    pub fn new(
        domain: Domain,
        resource: Resource,
        action: Arc<Action>,
        input: Map,
        opts: Opts,
    ) -> Self {
        Request {
            domain,
            resource,
            action,
            input,
            opts,
            atomic_changeset: None,
            not_atomic_reason: None,
            query_sort: None,
        }
    }
    pub fn kind(&self) -> Kind {
        Kind::of(&self.action)
    }
    pub fn strategies(&self) -> Vec<BulkStrategy> {
        self.opts.strategy.clone().unwrap_or_else(|| vec![BulkStrategy::Atomic])
    }
    pub fn allows(&self, strategy: BulkStrategy) -> bool {
        self.strategies().contains(&strategy)
    }
    fn writes_atomically(&self) -> Feature<'static> {
        if self.action.is_update_like() { Feature::UpdateQuery } else { Feature::DestroyQuery }
    }
    /// The records are read before they are written.
    pub fn read_action(&self) -> Result<Arc<Action>> {
        let named = |name: Atom| {
            self.resource.action(name).cloned().ok_or_else(|| {
                AshError::new(ErrorKind::NoSuchAction)
                    .resource(self.resource)
                    .with("action", name)
                    .with("type", ActionType::Read.as_atom())
            })
        };
        match (self.opts.read_action, self.action.atomic_upgrade_with) {
            (Some(name), _) | (None, Some(name)) => named(name),
            (None, None) => self.resource.require_primary_action(ActionType::Read).cloned(),
        }
    }

    /// Options that follow from other options, the data layer and the action.
    fn resolve(mut self, records_given: bool) -> Self {
        self.opts = self.opts.apply_scope();
        if Opts::is_true(self.opts.return_notifications) {
            self.opts.notify = Some(true);
        }
        if self.kind() == Kind::Destroy && !self.action.soft && self.opts.select.is_none() {
            self.opts.select = Some(self.resource.selected_by_default_attribute_names());
        }
        let supports_query = can(self.resource, Feature::UpdateQuery);
        let supports_errors = can(self.resource, Feature::ExprError);
        let given = self.opts.strategy.take().map(|mut given| {
            // Given records can only be found by their keys, one batch at a time.
            if records_given && given.contains(&BulkStrategy::Atomic) {
                given.retain(|strategy| *strategy != BulkStrategy::AtomicBatches);
                given.insert(0, BulkStrategy::AtomicBatches);
            }
            given
        });
        let mut strategies = match (supports_query, supports_errors) {
            (true, true) => given,
            (true, false) if self.action.is_update_like() => Some(given.unwrap_or(vec![
                BulkStrategy::Stream,
                BulkStrategy::AtomicBatches,
                BulkStrategy::Atomic,
            ])),
            _ => Some(vec![BulkStrategy::Stream]),
        };
        if let Some(minimum) = self.action.minimum_bulk_strategy {
            let allowed = match minimum {
                BulkStrategy::Atomic => vec![BulkStrategy::Atomic],
                BulkStrategy::AtomicBatches => {
                    vec![BulkStrategy::Atomic, BulkStrategy::AtomicBatches]
                }
                BulkStrategy::Stream => {
                    vec![BulkStrategy::Atomic, BulkStrategy::AtomicBatches, BulkStrategy::Stream]
                }
            };
            strategies = Some(match strategies {
                Some(mut given) => {
                    given.retain(|strategy| allowed.contains(strategy));
                    given
                }
                None => allowed,
            });
        }
        self.opts.strategy = strategies;
        self
    }

    pub(super) fn no_matching_strategy(&self, reasons: &[(&str, String)]) -> AshError {
        let requested = self.strategies().into_iter().map(|strategy| {
            Atom::new(match strategy {
                BulkStrategy::Atomic => "atomic",
                BulkStrategy::AtomicBatches => "atomic_batches",
                BulkStrategy::Stream => "stream",
            })
        });
        let error = AshError::new(ErrorKind::NoMatchingBulkStrategy)
            .resource(self.resource)
            .with("action", self.action.name)
            .with("requested_strategies", Value::list(requested));
        reasons.iter().fold(error, |error, (name, reason)| error.with(*name, reason.as_str()))
    }
    /// Whether the records of a query can be read in batches, or why not.
    fn check_streamable(&self, query: &Query) -> Result<(), AshError> {
        let allowed = self.opts.allow_stream_with.unwrap_or(StreamStrategy::Keyset);
        stream_strategy(query, None, Some(allowed)).map(|_| ())
    }

    // ---------------------------------------------------------------------------------- Queries

    /// Updates or destroys the records of a query.
    pub fn run_query(self, query: Query) -> BulkResult {
        self.query(query).unwrap_or_else(|error| failure(to_error_class(error)))
    }
    /// [`Request::run_query`] for one of several batches, which already has a span.
    fn run_batch(self, query: Query) -> BulkResult {
        let result = self.resolve(false).run_resolved_query(query);
        result.unwrap_or_else(|error| failure(to_error_class(error)))
    }
    /// Like [`Request::run_query`], but the caller decides how to get the results.
    pub fn query<T: Delivery>(self, query: Query) -> Result<T> {
        let request = self.resolve(false);
        let kind = request.atomic_changeset.is_none().then(|| request.kind());
        let (domain, resource) = (request.domain, request.resource);
        let (action, opts) = (request.action.clone(), request.opts.clone());
        let run = || request.run_resolved_query(query);
        bulk::instrument(kind, resource, domain, &action, &opts, run)
    }
    fn run_resolved_query<T: Delivery>(mut self, query: Query) -> Result<T> {
        let query = self.build_query(query)?;
        let atomic = match self.atomic_changeset(&query)? {
            Atomic::Atomic(changeset) => changeset,
            Atomic::NotAtomic(reason) => return self.read_first(query, reason),
        };
        if !atomic.valid {
            return Ok(T::done(streaming::invalid(&atomic)));
        }
        atomic::run(self, query, atomic).map(T::done)
    }
    /// Prepares the query for its read action. A query that already is keeps who it was built for.
    fn build_query(&mut self, query: Query) -> Result<Query> {
        let opts = std::mem::take(&mut self.opts);
        let mut query = if query.validated_for_action.is_some() {
            self.opts = helpers::set_opts_for_built_query(opts, Some(self.domain), &query)?;
            query
        } else {
            let (query, opts) = helpers::set_context_and_get_opts(Some(self.domain), query, opts)?;
            self.opts = opts;
            let mut read_opts = Opts::new().context(self.query_for());
            read_opts.actor = self.opts.actor.clone();
            read_opts.tenant = self.opts.tenant.clone();
            query.for_read(self.read_action()?.name, map! {}, read_opts)
        };
        query.domain = Some(self.domain);
        Ok(query)
    }
    /// Tells the preparations of the read action what the query is for.
    fn query_for(&self) -> Map {
        map! { query_for: Atom::new(self.kind().name()) }
    }

    fn atomic_changeset(&self, query: &Query) -> Result<Atomic<Changeset>> {
        let not_atomic = |reason: &str| Ok(Atomic::NotAtomic(reason.to_owned()));
        let updates = self.action.is_update_like();
        if let Some(reason) = &self.not_atomic_reason {
            return Ok(Atomic::NotAtomic(reason.clone()));
        }
        if !self.allows(BulkStrategy::Atomic) {
            return not_atomic("Not in requested strategies");
        }
        if query.action.as_ref().is_some_and(|action| action.manual.is_some()) {
            return not_atomic(if updates {
                "Manual read actions cannot be updated atomically"
            } else {
                "Manual read actions cannot be destroyed atomically"
            });
        }
        if let Some(reason) = query_hooks(query) {
            return not_atomic(reason);
        }
        if let Some(changeset) = &self.atomic_changeset {
            return Ok(Atomic::Atomic((**changeset).clone()));
        }
        if !can(self.resource, self.writes_atomically()) {
            return not_atomic(if updates {
                "data layer does not support updating a query"
            } else {
                "data layer does not support destroying a query"
            });
        }
        self.build_atomic_changeset()
    }
    fn build_atomic_changeset(&self) -> Result<Atomic<Changeset>> {
        let mut opts = self.opts.clone();
        opts.domain = Some(self.domain);
        Changeset::fully_atomic(self.resource, &self.action, self.input.clone(), opts)
    }

    /// Reads the records of a query and continues with those.
    fn read_first<T: Delivery>(self, query: Query, reason: String) -> Result<T> {
        let batch_size = self.opts.batch_size.unwrap_or(DEFAULT_BATCH_SIZE);
        let read_at_once = query.limit.is_some_and(|limit| limit < batch_size);
        if (self.action.is_update_like() || !read_at_once)
            && let Err(error) = self.check_streamable(&query)
        {
            let mut reasons = vec![
                ("not_stream_reason", "could not stream the query".to_owned()),
                ("footer", format!("Non stream reason:\n\n{}", error.message_text())),
            ];
            if self.action.is_update_like() {
                reasons.push(("not_atomic_reason", reason));
                return Err(self.no_matching_strategy(&reasons));
            }
            // For destroys, the error is about the action that reads the records.
            let read_action = query.action.as_ref().map(|action| action.name);
            return Err(self.no_matching_strategy(&reasons).with("action", read_action));
        }
        let query = match &self.opts.filter {
            Some(filter) => query.filter(filter.clone()),
            None => query,
        };
        let mut read_opts = self.opts.clone();
        read_opts.authorize =
            Some(self.opts.authorize == Some(true) && self.opts.authorize_query.unwrap_or(true));
        read_opts.context =
            Some(read_opts.context.unwrap_or_default().deep_merge(self.query_for()));
        read_opts.domain = Some(self.domain);
        let batch_size = self.action.is_update_like().then_some(batch_size);
        read_opts.batch_size = self.opts.stream_batch_size.or(batch_size);
        read_opts.load = None;
        read_opts.strict = None;
        read_opts.select = None;
        read_opts.action = None;
        read_opts.return_notifications = None;

        let mut request = self;
        request.not_atomic_reason = Some(reason);
        if let Some(changeset) = request.atomic_changeset.take() {
            // The changes ran on an atomic changeset before; what they added is still needed.
            let context = request.opts.context.take().unwrap_or_default();
            request.opts.context = Some(context.deep_merge(changeset.context.clone()));
        }
        if read_at_once {
            let action = query.action.clone();
            let records = read::unpaginated_read(query, action, read_opts)?;
            return request.run_records(Box::new(records.into_iter().map(Ok)), false);
        }
        request.query_sort = Some(SortInput::from(&query.sort));
        let domain = Some(request.domain);
        let read = std::iter::once_with(move || {
            read::stream::run(domain, query, read_opts)
                .unwrap_or_else(|error| Box::new(std::iter::once(Err(error))))
        });
        request.run_records(Box::new(read.flatten()), false)
    }

    // ---------------------------------------------------------------------------------- Records

    /// Updates or destroys the given records.
    pub fn run_list(self, records: impl Iterator<Item = Record> + Send + 'static) -> BulkResult {
        self.list(records).unwrap_or_else(|error| failure(to_error_class(error)))
    }
    /// Like [`Request::run_list`], but the caller decides how to get the results.
    pub fn list<T: Delivery>(
        self,
        records: impl Iterator<Item = Record> + Send + 'static,
    ) -> Result<T> {
        self.run_records(Box::new(records.map(Ok)), true)
    }
    /// `given` records come from the caller; the others were read by this action.
    fn run_records<T: Delivery>(self, records: RecordStream, given: bool) -> Result<T> {
        let mut request = self.resolve(given);
        if request.not_atomic_reason.is_none() && !request.allows(BulkStrategy::AtomicBatches) {
            request.not_atomic_reason =
                Some("Cannot perform atomic destroys on an enumerable of inputs".into());
        }
        let kind = Some(request.kind());
        let (domain, resource) = (request.domain, request.resource);
        let (action, opts) = (request.action.clone(), request.opts.clone());
        bulk::instrument(kind, resource, domain, &action, &opts, || {
            request.run_resolved_records(records)
        })
    }
    fn run_resolved_records<T: Delivery>(mut self, records: RecordStream) -> Result<T> {
        let subject = Changeset::new(self.resource);
        let opts = std::mem::take(&mut self.opts);
        let (_, opts) = helpers::set_context_and_get_opts(Some(self.domain), subject, opts)?;
        self.opts = opts;
        if let Err(error) = bulk::validate_multitenancy(self.resource, &self.action, &self.opts) {
            return T::failed(error, &self.opts);
        }

        let bulk = streaming::prepare(Some(self.domain), self.resource, &self.action, &self.opts);
        match self.plan() {
            Ok(Plan::Stream) => streaming::stream(bulk, records, self.input),
            Ok(Plan::Invalid(changeset)) => {
                Ok(T::done(streaming::invalid(&changeset).only_returned(&self.opts)))
            }
            Ok(Plan::AtomicBatches(changeset, query)) => {
                self.run_atomic_batches(bulk, *changeset, *query, records)
            }
            Err(error) => T::failed(error, &self.opts),
        }
    }

    /// Decides between atomic batches and going through the records. The error says why neither is
    /// possible.
    fn plan(&self) -> Result<Plan> {
        let reason = match self.atomic_batches()? {
            // An invalid update fails once for each batch instead.
            Atomic::Atomic((changeset, _)) if !changeset.valid && !self.action.is_update_like() => {
                return Ok(Plan::Invalid(changeset));
            }
            Atomic::Atomic((changeset, query)) => {
                let mut read = Query::new(self.resource);
                read.action = Some(match self.action.is_update_like() {
                    true => self.read_action()?,
                    false => self.resource.require_primary_action(ActionType::Read)?.clone(),
                });
                match self.check_streamable(&read) {
                    Ok(()) => return Ok(Plan::AtomicBatches(changeset, query)),
                    Err(_) if self.allows(BulkStrategy::Stream) => return Ok(Plan::Stream),
                    Err(error) => {
                        let not_streamable = "could not stream the query".to_owned();
                        let mut reasons = vec![
                            ("not_atomic_batches_reason", not_streamable.clone()),
                            ("not_stream_reason", not_streamable),
                            ("footer", format!("Non stream reason:\n\n{}", error.message_text())),
                        ];
                        let not_atomic = self.not_atomic_reason.clone();
                        reasons.extend(not_atomic.map(|reason| ("not_atomic_reason", reason)));
                        return Err(self.no_matching_strategy(&reasons));
                    }
                }
            }
            Atomic::NotAtomic(reason) => reason,
        };
        if self.allows(BulkStrategy::Stream) {
            return Ok(Plan::Stream);
        }
        let mut reasons = vec![("not_atomic_batches_reason", reason)];
        if let Some(reason) = &self.not_atomic_reason {
            reasons.push(("not_atomic_reason", reason.clone()));
        }
        Err(self.no_matching_strategy(&reasons))
    }
    /// The changeset for all batches, and the query that they are found with.
    fn atomic_batches(&self) -> Result<Atomic<(Box<Changeset>, Box<Query>)>> {
        let updates = self.action.is_update_like();
        let not_atomic = |reason: &str| Ok(Atomic::NotAtomic(reason.to_owned()));
        if !self.allows(BulkStrategy::AtomicBatches) {
            return not_atomic("Not in requested strategies");
        }
        if self.resource.primary_key().is_empty() {
            return not_atomic(if updates {
                "cannot atomically update a stream without a primary key"
            } else {
                "cannot atomically destroy a stream without a primary key"
            });
        }
        let primary = self.resource.require_primary_action(ActionType::Read);
        let read_action = match self.read_action() {
            Ok(action) if updates || primary.is_ok() => action,
            _ => {
                return not_atomic(if updates {
                    "cannot atomically update a stream without a primary read action"
                } else {
                    "cannot atomically destroy a stream without a primary read action"
                });
            }
        };
        if read_action.manual.is_some() {
            return not_atomic("Manual read actions cannot be updated atomically");
        }
        if !can(self.resource, self.writes_atomically()) {
            return not_atomic(if updates {
                "data layer does not support updating a query"
            } else {
                "data layer does not support destroying a query"
            });
        }
        let changeset = match self.build_atomic_changeset()? {
            Atomic::Atomic(changeset) => changeset,
            Atomic::NotAtomic(reason) => return Ok(Atomic::NotAtomic(reason)),
        };
        // Its preparations could add hooks, so the query is built before deciding, and only once.
        let mut opts =
            Opts::new().authorize(false).context(changeset.context.clone().merge(self.query_for()));
        opts.actor = self.opts.actor.clone();
        opts.tenant = changeset.tenant.clone();
        opts.tracer = self.opts.tracer.clone();
        let mut query = Query::new(self.resource);
        query.private.internal = true;
        let query = query.for_read(read_action.name, map! {}, opts);
        if let Some(reason) = query_hooks(&query) {
            return not_atomic(reason);
        }
        Ok(Atomic::Atomic((Box::new(changeset), Box::new(query))))
    }

    fn run_atomic_batches<T: Delivery>(
        self,
        bulk: Bulk,
        changeset: Changeset,
        query: Query,
        records: RecordStream,
    ) -> Result<T> {
        atomic::warn_on_aggregates(&bulk, BulkStrategy::AtomicBatches);
        let preferred = data_layer::default_bulk_batch_size(self.resource, &self.action);
        let batch_size = self.opts.batch_size.or(preferred).unwrap_or(DEFAULT_BATCH_SIZE);
        let mut query = helpers::unscope_write_read_as_of(query, changeset.as_of.as_ref());
        query = query.select(&[]);
        if let Some(sort) = &self.query_sort {
            query = query.sort(sort.clone());
        }
        let read_action = query.action.as_ref().map(|action| action.name);
        // Authorization that needs each record can only happen by going through them.
        let strategies = if self.action.is_update_like() && self.allows(BulkStrategy::Stream) {
            vec![BulkStrategy::Atomic, BulkStrategy::Stream]
        } else {
            vec![BulkStrategy::Atomic]
        };
        let opts = Opts {
            strategy: Some(strategies),
            read_action,
            authorize_query: Some(false),
            tenant: changeset.tenant.clone(),
            return_errors: Some(true),
            batch_size: None,
            sorted: None,
            max_concurrency: None,
            // Each batch is all or nothing.
            transaction: match bulk.transaction() {
                BulkTransaction::None => Some(BulkTransaction::Batch),
                other => Some(other),
            },
            return_notifications: match bulk.runs_in_one_transaction() {
                true => Some(bulk.notifies()),
                false => self.opts.return_notifications,
            },
            ..self.opts.clone()
        };
        let handle = move |bulk: &Bulk, batch: Vec<(usize, Record)>, out: &mut Collected| {
            let position = batch.first().map_or(0, |(index, _)| *index);
            let records: Vec<Record> = batch.into_iter().map(|(_, record)| record).collect();
            let query = query.clone().filter(primary_key_filter(self.resource, &records));
            let request = Request {
                opts: opts.clone(),
                atomic_changeset: Some(Box::new(changeset.clone())),
                not_atomic_reason: None,
                query_sort: None,
                ..self.clone()
            };
            let result = request.run_batch(query);
            out.notify(result.notifications.unwrap_or_default());
            out.any_success |= result.status != crate::BulkStatus::Error;
            let mut written = result.records.unwrap_or_default();
            if Opts::is_true(self.opts.sorted) {
                put_positions(&mut written, &records, position, bulk.kind);
            }
            written.into_iter().for_each(|record| out.record(record));
            for error in result.errors.unwrap_or_default() {
                out.error(bulk.stop(error)?);
            }
            Ok(())
        };
        T::of(Batches::new(Arc::new(bulk), records, batch_size, handle))
    }
}

/// How given records are written.
enum Plan {
    Stream,
    AtomicBatches(Box<Changeset>, Box<Query>),
    Invalid(Box<Changeset>),
}

fn query_hooks(query: &Query) -> Option<&'static str> {
    if !query.before_action.is_empty() {
        Some("cannot atomically update a query if it has `before_action` hooks")
    } else if !query.after_action.is_empty() {
        Some("cannot atomically update a query if it has `after_action` hooks")
    } else {
        None
    }
}

/// Notes the position of the given records in the records that were written for them.
fn put_positions(written: &mut [Record], given: &[Record], first: usize, kind: Kind) {
    let positions: HashMap<Map, usize> =
        given.iter().enumerate().map(|(at, record)| (record.primary_key(), first + at)).collect();
    for record in written {
        if let Some(position) = positions.get(&record.primary_key()) {
            record.put_metadata(results::index_metadata(kind), *position);
        }
    }
}

/// Matches records by their primary keys.
pub(super) fn primary_key_filter(resource: Resource, records: &[Record]) -> Expr {
    match resource.primary_key() {
        [key] => Expr::field(*key).is_in(Value::list(records.iter().map(|r| r.value(*key)))),
        keys => records
            .iter()
            .filter_map(|record| {
                keys.iter().map(|key| Expr::field(*key).eq(record.value(*key))).reduce(Expr::and)
            })
            .reduce(Expr::or)
            .unwrap_or(Expr::Value(Value::Bool(false))),
    }
}
