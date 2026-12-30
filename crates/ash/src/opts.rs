//! Options of actions.

use crate::changeset::Changeset;
use crate::load::LoadStatement;
use crate::resource::{Accept, AuthorizeWith, BulkStrategy, UpsertFields};
use crate::temporal::AsOf;
use crate::tracer::TracerRef;
use crate::{Atom, Domain, Expr, Map, Query, Record, Resource, Scope, Value};
use std::sync::Arc;

/// How transactions are used by bulk actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BulkTransaction {
    /// One transaction around everything.
    All,
    /// One per batch.
    Batch,
    /// No transaction.
    None,
}
/// How a stream loads its records.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum StreamStrategy {
    /// Every batch starts after the last record of the one before.
    Keyset,
    /// Every batch skips the records that were read. Changes in between can move them.
    Offset,
    /// Reads everything at once.
    FullRead,
}

/// An option that may be unset.
trait OrDefault {
    fn or_default(self, default: Self) -> Self;
}
impl<T> OrDefault for Option<T> {
    fn or_default(self, default: Self) -> Self {
        self.or(default)
    }
}
impl<T> OrDefault for Vec<T> {
    fn or_default(self, default: Self) -> Self {
        if self.is_empty() { default } else { self }
    }
}

macro_rules! opts {
    ($($(#[$doc:meta])* $name:ident: $ty:ty $(= $setter:ident($arg:ty) |$v:ident| $conv:expr)?),* $(,)?) => {
        /// The options of every function that builds or runs actions.
        ///
        /// All functions share this type; each uses the options that apply to it. Every option is
        /// unset by default, and every option has a setter with the same name:
        ///
        /// ```
        /// use ash::prelude::*;
        /// # resource! {
        /// #     pub User, domain: Blog, data_layer: Ets;
        /// #     attributes { uuid_primary_key :id }
        /// #     actions { defaults [:read, :create] }
        /// # }
        /// # resource! {
        /// #     pub Post, domain: Blog, data_layer: Ets;
        /// #     attributes { uuid_primary_key :id }
        /// #     relationships { belongs_to :author, User }
        /// #     actions { defaults [:read] }
        /// # }
        /// # domain! { pub Blog; resources { resource User  resource Post } }
        ///
        /// # fn main() -> ash::Result<()> {
        /// # let user = ash::create_input(User, (), ())?;
        /// ash::read(Post, Opts::new().actor(&user).load(["author"]))?;
        /// // The same, written with the macro
        /// ash::read(Post, opts! { actor: &user, load: ["author"] })?;
        /// // No options
        /// ash::read(Post, ())?;
        /// # Ok(())
        /// # }
        /// ```
        #[derive(Clone, Default)]
        pub struct Opts { $($(#[$doc])* pub $name: $ty),* }
        impl Opts {
            $($(
                #[doc = concat!("Sets [`Opts::", stringify!($name), "`](#structfield.", stringify!($name), ").")]
                pub fn $setter(mut self, $v: $arg) -> Self { self.$name = $conv; self }
            )?)*
            /// Uses `defaults` for every option that is not set.
            pub fn or(self, defaults: Opts) -> Self {
                Opts { $($name: OrDefault::or_default(self.$name, defaults.$name)),* }
            }
        }
    };
}
opts! {
    // Everything
    /// The domain to use, for resources that do not have one.
    domain: Option<Domain> = domain(Domain) |v| Some(v),
    /// The action to use, instead of the primary action.
    action: Option<Atom> = action(impl Into<Atom>) |v| Some(v.into()),
    /// Who is performing the action. An explicit `nil` is different from no actor.
    actor: Option<Value> = actor(impl Into<Value>) |v| Some(v.into()),
    /// The tenant that the data belongs to.
    tenant: Option<Value> = tenant(impl Into<Value>) |v| v.into().into_option(),
    /// The instant or period for temporal resources.
    as_of: Option<AsOf> = as_of(impl Into<AsOf>) |v| v.into().into_option(),
    /// Whether to run authorizers. Defaults to the `authorize` setting of the domain.
    authorize: Option<bool> = authorize(bool) |v| Some(v),
    /// Receives the spans of the action, next to the configured tracers.
    tracer: Vec<TracerRef> = tracer(TracerRef) |v| vec![v],
    /// Merged into the context of the action, which changes and other extensions can read. What is
    /// under the key `shared` is passed on to nested actions.
    context: Option<Map> = context(impl Into<Map>) |v| Some(v.into()),
    /// Milliseconds.
    timeout: Option<u64> = timeout(u64) |v| Some(v),
    /// Provides defaults for actor, tenant, context, tracer, as_of and authorize.
    scope: Option<Arc<dyn Scope>> = scope(impl Scope + 'static) |v| Some(Arc::new(v)),
    /// Input that is ignored when the action does not know it: names, or [`Accept::All`].
    skip_unknown_inputs: Option<Accept> = skip_unknown_inputs(impl Into<Accept>) |v| Some(v.into()),
    /// What to load on the resulting records.
    load: Option<LoadStatement> = load(impl Into<LoadStatement>) |v| Some(v.into()),
    /// Values for arguments that are not public.
    private_arguments: Option<Map> = private_arguments(impl Into<Map>) |v| Some(v.into()),

    // Reads
    /// Which page to read. The result is a page then, if the action supports it.
    page: Option<crate::page::PageOpts> = page(impl Into<crate::page::PageOpts>) |v| Some(v.into()),
    /// How to lock the records that are read.
    lock: Option<crate::data_layer::LockType> = lock(impl Into<crate::data_layer::LockType>) |v| Some(v.into()),
    /// Threads used to load relationships and calculations. 0 loads in sequence.
    max_concurrency: Option<usize> = max_concurrency(usize) |v| Some(v),
    /// Keep loaded values instead of loading them again.
    reuse_values: Option<bool> = reuse_values(bool) |v| Some(v),
    /// Only load what is not loaded yet (`Ash.load/3`).
    lazy: Option<bool> = lazy(bool) |v| Some(v),
    /// Only select the attributes that are needed by the load statement.
    strict: Option<bool> = strict(bool) |v| Some(v),
    /// Fail when there are records that the actor may not see, instead of leaving them out.
    authorize_with: Option<AuthorizeWith> = authorize_with(AuthorizeWith) |v| Some(v),
    /// Return an error instead of nothing when there is no record.
    not_found_error: Option<bool> = not_found_error(bool) |v| Some(v),
    /// The base query of a code interface function.
    query: Option<Box<Query>> = query(impl Into<Query>) |v| Some(Box::new(v.into())),
    /// Streams the results of a code interface function.
    stream: Option<bool> = stream(bool) |v| Some(v),
    /// The least efficient strategy that a stream may use. Defaults to [`StreamStrategy::Keyset`].
    allow_stream_with: Option<StreamStrategy> = allow_stream_with(StreamStrategy) |v| Some(v),
    /// The strategy that a stream has to use.
    stream_with: Option<StreamStrategy> = stream_with(StreamStrategy) |v| Some(v),
    /// Aggregates: apply field policies to the aggregated fields.
    authorize_fields: Option<bool> = authorize_fields(bool) |v| Some(v),
    /// Aggregates: only count records that have a value for this field.
    field: Option<Atom> = field(impl Into<Atom>) |v| Some(v.into()),
    /// Aggregates: ignore repeated values.
    uniq: Option<bool> = uniq(bool) |v| Some(v),
    /// Aggregates: keep `nil` values.
    include_nil: Option<bool> = include_nil(bool) |v| Some(v),
    /// Aggregates: what to return instead of `nil`.
    default_value: Option<Value> = default_value(impl Into<Value>) |v| Some(v.into()),

    // Create, update and destroy
    /// The attributes that a bulk action returns. All of them by default. Single records use
    /// [`Changeset::select`].
    select: Option<Vec<Atom>> = select(&[&str]) |v| Some(v.iter().map(|s| Atom::new(s)).collect()),
    /// Whether an error rolls back the transaction.
    rollback_on_error: Option<bool> = rollback_on_error(bool) |v| Some(v),
    /// Added to the `metadata` of the notifications.
    notification_metadata: Option<Map> = notification_metadata(impl Into<Map>) |v| Some(v.into()),
    /// Additional input.
    params: Option<Map> = params(impl Into<Map>) |v| Some(v.into()),
    /// Update the record instead when it exists already.
    upsert: Option<bool> = upsert(bool) |v| Some(v),
    /// The identity that finds the existing record of an upsert. Defaults to the primary key.
    upsert_identity: Option<Atom> = upsert_identity(impl Into<Atom>) |v| Some(v.into()),
    /// What an upsert changes on an existing record. Defaults to the fields that are not set by a
    /// default.
    upsert_fields: Option<UpsertFields> = upsert_fields(UpsertFields) |v| Some(v),
    /// Only existing records that match are updated by an upsert.
    upsert_condition: Option<Expr> = upsert_condition(Expr) |v| Some(v),
    /// Return the existing record when `upsert_condition` prevented the update.
    return_skipped_upsert: Option<bool> = return_skipped_upsert(bool) |v| Some(v),
    /// Whether an upsert applies update defaults, such as `updated_at`. True by default.
    touch_update_defaults: Option<bool> = touch_update_defaults(bool) |v| Some(v),
    /// Whether an update may be done atomically instead, when that is possible.
    atomic_upgrade: Option<bool> = atomic_upgrade(bool) |v| Some(v),
    /// Return the destroyed record.
    return_destroyed: Option<bool> = return_destroyed(bool) |v| Some(v),
    /// Whether a changeset has to have every required value when it is built. Otherwise missing
    /// values are only an error when the action runs. True by default.
    require: Option<bool> = require(bool) |v| Some(v),
    /// The base changeset of a code interface function.
    changeset: Option<Box<Changeset>> = changeset(Changeset) |v| Some(Box::new(v)),

    // Bulk actions
    /// The resource of the records of a bulk action, when it is given a stream or identifiers.
    resource: Option<Resource> = resource(Resource) |v| Some(v),
    /// The read action that finds the records of a bulk action.
    read_action: Option<Atom> = read_action(impl Into<Atom>) |v| Some(v.into()),
    /// Skip casting of the input, because it has the right types already.
    assume_casted: Option<bool> = assume_casted(bool) |v| Some(v),
    /// Whether the query of a bulk action is authorized. True by default.
    authorize_query: Option<bool> = authorize_query(bool) |v| Some(v),
    /// Like `authorize_with`, for the query of a bulk action.
    authorize_query_with: Option<AuthorizeWith> = authorize_query_with(AuthorizeWith) |v| Some(v),
    /// Like `authorize_with`, for the updates and destroys of a bulk action.
    authorize_changeset_with: Option<AuthorizeWith> = authorize_changeset_with(AuthorizeWith) |v| Some(v),
    /// Return the records of a bulk action, in [`BulkResult::records`](crate::BulkResult::records).
    return_records: Option<bool> = return_records(bool) |v| Some(v),
    /// Return records in the order of the input.
    sorted: Option<bool> = sorted(bool) |v| Some(v),
    /// Return the errors of a bulk action, in [`BulkResult::errors`](crate::BulkResult::errors).
    /// Otherwise they are only counted.
    return_errors: Option<bool> = return_errors(bool) |v| Some(v),
    /// Return the notifications instead of sending them.
    return_notifications: Option<bool> = return_notifications(bool) |v| Some(v),
    /// Do not warn when the results of a bulk action are streamed, but nothing except of errors is
    /// returned.
    return_nothing: Option<bool> = return_nothing(bool) |v| Some(v),
    /// Stop a bulk action at the first error.
    stop_on_error: Option<bool> = stop_on_error(bool) |v| Some(v),
    /// Send notifications.
    notify: Option<bool> = notify(bool) |v| Some(v),
    /// How many records a bulk action writes, or a stream reads, at once.
    batch_size: Option<usize> = batch_size(usize) |v| Some(v),
    /// How many records a bulk action reads at once when it streams a query.
    stream_batch_size: Option<usize> = stream_batch_size(usize) |v| Some(v),
    /// How a bulk action uses transactions. Defaults to one for each batch.
    transaction: Option<BulkTransaction> = transaction(BulkTransaction) |v| Some(v),
    /// Allowed strategies, for updates and destroys. Defaults to atomic only.
    strategy: Option<Vec<BulkStrategy>> = strategy(&[BulkStrategy]) |v| Some(v.to_vec()),
    /// Additional atomic updates.
    atomic_update: Option<Vec<(Atom, Expr)>> = atomic_update(Vec<(Atom, Expr)>) |v| Some(v),
    /// Only updates or destroys records that match.
    filter: Option<Expr> = filter(impl Into<Expr>) |v| Some(v.into()),
    /// Changes each changeset of a bulk action before it is validated.
    transform_changeset: Option<Arc<dyn Fn(Changeset) -> Changeset + Send + Sync>>
        = transform_changeset(impl Fn(Changeset) -> Changeset + Send + Sync + 'static) |v| Some(Arc::new(v)),
    /// Runs after the action, for each record.
    after_action: Option<crate::changeset::AfterActionFn>,
    /// Set by Ash to only apply field policies to these fields.
    for_fields: Option<Vec<Atom>>,
    /// Set by Ash when related records are managed: the relationship and its source.
    accessing_from: Option<(Resource, Atom)>,
    /// Options that only apply to bulk calls of a code interface function.
    bulk_options: Option<Box<Opts>> = bulk_options(Opts) |v| Some(Box::new(v)),
    /// Options that only apply to streaming calls of a code interface function.
    stream_options: Option<Box<Opts>> = stream_options(Opts) |v| Some(Box::new(v)),

    // Calculations
    /// The arguments of a calculation.
    args: Option<Map> = args(impl Into<Map>) |v| Some(v.into()),
    /// Values for the fields that a calculation refers to.
    refs: Option<Map> = refs(impl Into<Map>) |v| Some(v.into()),
    /// The record that a calculation is evaluated for.
    record: Option<Box<Record>> = record(impl Into<Record>) |v| Some(Box::new(v.into())),
    /// Whether the data layer may be used to evaluate an expression.
    use_data_layer: Option<bool> = use_data_layer(bool) |v| Some(v),

    // Authorization checks
    /// What `can?` returns when the answer depends on data that is not available.
    maybe_is: Option<Value> = maybe_is(impl Into<Value>) |v| Some(v.into()),
    /// Whether a check adds a filter to the query, or an expression that raises an error for records
    /// that the actor may not see.
    filter_with: Option<AuthorizeWith> = filter_with(AuthorizeWith) |v| Some(v),
    /// Whether an invalid action counts as not allowed.
    validate: Option<bool> = validate(bool) |v| Some(v),
    /// Whether this only asks if something would be allowed, which can use the data at hand. True by
    /// default.
    pre_flight: Option<bool> = pre_flight(bool) |v| Some(v),
    /// Whether a check may read data to find out. True by default.
    run_queries: Option<bool> = run_queries(bool) |v| Some(v),
    /// The records that the action is about.
    data: Option<Vec<Record>> = data(Vec<Record>) |v| Some(v),
    /// Return the query, changeset or input with everything applied that authorization needs.
    alter_source: Option<bool> = alter_source(bool) |v| Some(v),
    /// The query that the filters of a check are added to.
    base_query: Option<Box<Query>> = base_query(impl Into<Query>) |v| Some(Box::new(v.into())),
    /// Whether a check has to be decided without looking at records.
    no_check: Option<bool> = no_check(bool) |v| Some(v),
    /// The error to return when `no_check` is set but the answer depends on data.
    on_must_pass_strict_check: Option<crate::AshError> = on_must_pass_strict_check(crate::AshError) |v| Some(v),
    /// Return the reason why something is not allowed.
    return_forbidden_error: Option<bool> = return_forbidden_error(bool) |v| Some(v),
    /// Log how a check was decided.
    log: Option<bool> = log(bool) |v| Some(v),
    /// Set to `false` to not log why something is forbidden, whatever the configuration says.
    log_policy_breakdown: Option<bool> = log_policy_breakdown(bool) |v| Some(v),
    /// Stop at the first check that fails.
    short_circuit: Option<bool> = short_circuit(bool) |v| Some(v),
    /// Whether fields whose visibility depends on the record count as visible.
    filter_is: Option<bool> = filter_is(bool) |v| Some(v),
    /// The changeset that is applied to the records of a query that is authorized.
    atomic_changeset: Option<Box<Changeset>> = atomic_changeset(Changeset) |v| Some(Box::new(v)),
}

impl Opts {
    pub fn new() -> Self {
        Opts::default()
    }
    /// The options that a scope carries. Usually it is enough to pass it as the `scope` option.
    pub fn from_scope(scope: impl Scope + 'static) -> Self {
        Opts::new().scope(scope).apply_scope()
    }
    /// Applies `scope`, with explicitly given options winning. Contexts are merged, and the tracers
    /// of the scope are added to the given ones.
    pub fn apply_scope(mut self) -> Self {
        if let Some(scope) = self.scope.take() {
            if self.actor.is_none() {
                self.actor = scope.actor();
            }
            if self.tenant.is_none() {
                self.tenant = scope.tenant();
            }
            if self.authorize.is_none() {
                self.authorize = scope.authorize();
            }
            if self.as_of.is_none() {
                self.as_of = scope.as_of();
            }
            for tracer in scope.tracer().unwrap_or_default() {
                if !self.tracer.contains(&tracer) {
                    self.tracer.push(tracer);
                }
            }
            if let Some(context) = scope.context() {
                self.context = Some(match self.context.take() {
                    Some(own) => context.deep_merge(own),
                    None => context,
                });
            }
        }
        self
    }
    /// Whether an option is set to `true`.
    pub fn is_true(option: Option<bool>) -> bool {
        option == Some(true)
    }
}
impl std::fmt::Debug for Opts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Opts")
            .field("action", &self.action)
            .field("actor", &self.actor)
            .field("tenant", &self.tenant)
            .field("authorize", &self.authorize)
            .field("context", &self.context)
            .finish_non_exhaustive()
    }
}
/// No options.
impl From<()> for Opts {
    fn from(_: ()) -> Self {
        Opts::default()
    }
}
impl From<&Context> for Opts {
    fn from(value: &Context) -> Self {
        value.to_opts()
    }
}
use crate::Context;

/// Builds [`Opts`](crate::Opts): `opts!{ actor: &user, authorize: false, load: ["author"] }`.
#[macro_export]
macro_rules! opts {
    ($($name:ident: $value:expr),* $(,)?) => {
        $crate::Opts::new()$(.$name($value))*
    };
}
