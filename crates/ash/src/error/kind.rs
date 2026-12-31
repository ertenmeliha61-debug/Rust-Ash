use super::ErrorClass;
use crate::{Atom, Expr, Value};
use parking_lot::RwLock;
use std::collections::HashMap;
use std::sync::LazyLock;

macro_rules! kinds {
    ($($(#[$doc:meta])* $name:ident($class:ident) = $module:literal),* $(,)?) => {
        /// What went wrong. Named after the last segment of the matching Elixir module; see
        /// [`ErrorKind::name`] for the full name. The documented fields are set on the error.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        pub enum ErrorKind {
            /// Groups other errors. The class is found in [`super::AshError::class`].
            Class,
            /// A user defined kind: a name, and the class it belongs to.
            Custom(&'static str, ErrorClass),
            $($(#[$doc])* $name),*
        }
        const KINDS: &[ErrorKind] = &[$(ErrorKind::$name),*];
        impl ErrorKind {
            pub fn class(&self) -> ErrorClass {
                match self {
                    ErrorKind::Class => ErrorClass::Unknown,
                    ErrorKind::Custom(_, class) => *class,
                    $(ErrorKind::$name => ErrorClass::$class),*
                }
            }
            /// The name of the Elixir exception, for example `Ash.Error.Changes.InvalidAttribute`.
            pub fn name(&self) -> &'static str {
                match self {
                    ErrorKind::Class => "Ash.Error",
                    ErrorKind::Custom(name, _) => name,
                    $(ErrorKind::$name => concat!("Ash.Error.", $module)),*
                }
            }
        }
    };
}

impl ErrorKind {
    /// See [`AshError::too_many_requests`](super::AshError::too_many_requests). Upstream has nothing like it.
    pub const TOO_MANY_REQUESTS: ErrorKind =
        ErrorKind::Custom("Limits.TooManyRequests", ErrorClass::Forbidden);
    /// See [`AshError::unavailable`](super::AshError::unavailable). Upstream has nothing like it.
    pub const UNAVAILABLE: ErrorKind = ErrorKind::Custom("Limits.Unavailable", ErrorClass::Unknown);
}

kinds! {
    // Changes
    /// `resource`
    ActionRequiresActor(Invalid) = "Changes.ActionRequiresActor",
    /// `field, message, value`
    InvalidArgument(Invalid) = "Changes.InvalidArgument",
    /// `resource, as_of, message`
    InvalidAsOf(Invalid) = "Changes.InvalidAsOf",
    /// `field, message, private_vars, value, required?`
    InvalidAttribute(Invalid) = "Changes.InvalidAttribute",
    /// `fields, message, validation, value`
    InvalidChanges(Invalid) = "Changes.InvalidChanges",
    /// `relationship, message`
    InvalidRelationship(Invalid) = "Changes.InvalidRelationship",
    /// `resource, attribute`
    NoSuchAttribute(Invalid) = "Changes.NoSuchAttribute",
    /// `resource, relationship`
    NoSuchRelationship(Invalid) = "Changes.NoSuchRelationship",
    /// `resource, field, period, within`
    PeriodOutOfBounds(Invalid) = "Changes.PeriodOutOfBounds",
    /// `field, type, resource`
    Required(Invalid) = "Changes.Required",
    /// `resource, filter, field`
    StaleRecord(Invalid) = "Changes.StaleRecord",
    // Action
    /// `field, message, value`
    InvalidActionArgument(Invalid) = "Action.InvalidArgument",
    // Forbidden
    /// `filter, resource, action, reason`
    CannotFilterCreates(Forbidden) = "Forbidden.CannotFilterCreates",
    /// `domain`
    DomainRequiresActor(Forbidden) = "Forbidden.DomainRequiresActor",
    /// `domain`
    DomainRequiresAuthorization(Forbidden) = "Forbidden.DomainRequiresAuthorization",
    /// `resource, field`
    ForbiddenFieldAccess(Forbidden) = "Forbidden.ForbiddenField",
    /// `source`
    InitialDataRequired(Forbidden) = "Forbidden.InitialDataRequired",
    MustPassStrictCheck(Forbidden) = "Forbidden.MustPassStrictCheck",
    /// `authorizer`
    Placeholder(Forbidden) = "Forbidden.Placeholder",
    /// Carries a `crate::policy::PolicyBreakdown` as its source.
    Policy(Forbidden) = "Forbidden.Policy",
    // Framework
    /// `message`: a bug in Ash.
    AssumptionFailed(Framework) = "Framework.AssumptionFailed",
    /// `message`: something was used incorrectly. Elixir raises an `ArgumentError`.
    InvalidUsage(Framework) = "Framework.InvalidUsage",
    /// `resource, change, reason`
    CanNotBeAtomic(Framework) = "Framework.CanNotBeAtomic",
    /// `flag, heading`
    FlagAssertionFailed(Framework) = "Framework.FlagAssertionFailed",
    /// `message`
    InvalidReturnType(Framework) = "Framework.InvalidReturnType",
    /// `resource, as_of, load`
    LoadOverRange(Framework) = "Framework.LoadOverRange",
    /// `resource, action, reason`
    MustBeAtomic(Framework) = "Framework.MustBeAtomic",
    /// `resource, action, as_of`
    NotAtomicOverRange(Framework) = "Framework.NotAtomicOverRange",
    /// `resource, action, module, type`
    NotTemporalSafe(Framework) = "Framework.NotTemporalSafe",
    /// `resource, action, option, given, set`
    OptionAlreadySet(Framework) = "Framework.OptionAlreadySet",
    /// `diff, explain`
    PendingCodegen(Framework) = "Framework.PendingCodegen",
    SynchronousEngineStuck(Framework) = "Framework.SynchronousEngineStuck",
    /// `subject, module`
    UnsupportedSubject(Framework) = "Framework.UnsupportedSubject",
    /// `errors, module`: a resource or domain definition is invalid (Spark's `DslError`).
    InvalidDsl(Framework) = "Framework.InvalidDsl",
    // Invalid
    /// `resource, action`
    ActionRequiresPagination(Invalid) = "Invalid.ActionRequiresPagination",
    /// `resource, action_type`
    AtomicsNotSupported(Invalid) = "Invalid.AtomicsNotSupported",
    /// `message, type, expectation, resource, action`
    InvalidActionType(Framework) = "Invalid.InvalidActionType",
    /// `field, message, value`
    InvalidCustomInput(Invalid) = "Invalid.InvalidCustomInput",
    /// `resource, value`
    InvalidPrimaryKey(Invalid) = "Invalid.InvalidPrimaryKey",
    /// `resource, field`
    InvalidStoredData(Invalid) = "Invalid.InvalidStoredData",
    LimitRequired(Invalid) = "Invalid.LimitRequired",
    /// `count, at_least?, query`, where the query is a text.
    MultipleResults(Invalid) = "Invalid.MultipleResults",
    /// `resource, identity`
    NoIdentityFound(Invalid) = "Invalid.NoIdentityFound",
    /// `resource, action, requested_strategies, not_atomic_reason, not_stream_reason, ...`
    NoMatchingBulkStrategy(Invalid) = "Invalid.NoMatchingBulkStrategy",
    /// `resource, type`
    NoPrimaryAction(Invalid) = "Invalid.NoPrimaryAction",
    /// `resource, action, type`
    NoSuchAction(Invalid) = "Invalid.NoSuchAction",
    /// `calculation, resource, action, input, inputs, did_you_mean`
    NoSuchInput(Invalid) = "Invalid.NoSuchInput",
    /// `resource, message`
    NoSuchResource(Invalid) = "Invalid.NoSuchResource",
    /// `resource, action`
    NonCountableAction(Invalid) = "Invalid.NonCountableAction",
    /// `resource, action, for_bulk_update, for_bulk_destroy, types`
    NonStreamableAction(Invalid) = "Invalid.NonStreamableAction",
    PaginationRequired(Invalid) = "Invalid.PaginationRequired",
    /// `resource, domain`
    ResourceNotAllowed(Invalid) = "Invalid.ResourceNotAllowed",
    /// `resource`
    TenantRequired(Invalid) = "Invalid.TenantRequired",
    /// `name, timeout`
    Timeout(Invalid) = "Invalid.Timeout",
    /// `resource`
    TimeoutNotSupported(Invalid) = "Invalid.TimeoutNotSupported",
    /// `resource, source, reason`
    Unavailable(Invalid) = "Invalid.Unavailable",
    // Load
    /// `resource, relationship, load_path`. The errors of the query are the grouped errors
    /// ([`super::ErrorData::errors`]).
    InvalidLoadQuery(Invalid) = "Load.InvalidQuery",
    /// `resource, relationship, load_path`
    NoSuchRelationshipLoad(Invalid) = "Load.NoSuchRelationship",
    // Page
    /// `value, key`
    InvalidKeyset(Invalid) = "Page.InvalidKeyset",
    // Query
    /// `resource, feature, type`
    AggregatesNotSupported(Invalid) = "Query.AggregatesNotSupported",
    /// `resource, as_of`
    AsOfNotAnInstant(Invalid) = "Query.AsOfNotAnInstant",
    /// `resource, calculation`
    CalculationRequiresPrimaryKey(Invalid) = "Query.CalculationRequiresPrimaryKey",
    /// `resource, feature`
    CalculationsNotSupported(Invalid) = "Query.CalculationsNotSupported",
    /// `field, message, value`
    InvalidQueryArgument(Invalid) = "Query.InvalidArgument",
    /// `calculation, field, message, value`
    InvalidCalculationArgument(Invalid) = "Query.InvalidCalculationArgument",
    /// `expression, message`
    InvalidExpression(Invalid) = "Query.InvalidExpression",
    /// `field, simple_equality?, nil_check?`
    InvalidFilterReference(Invalid) = "Query.InvalidFilterReference",
    /// `message, value, context`
    InvalidFilterValue(Invalid) = "Query.InvalidFilterValue",
    /// `limit`
    InvalidLimit(Invalid) = "Query.InvalidLimit",
    /// `load`
    InvalidLoad(Invalid) = "Query.InvalidLoad",
    /// `offset`
    InvalidOffset(Invalid) = "Query.InvalidOffset",
    /// `page`
    InvalidPage(Invalid) = "Query.InvalidPage",
    /// `field, message, value`
    InvalidQuery(Invalid) = "Query.InvalidQuery",
    /// `sort`
    InvalidSort(Invalid) = "Query.InvalidSort",
    /// `order`
    InvalidSortOrder(Invalid) = "Query.InvalidSortOrder",
    /// `resource, lock_type`
    LockNotSupported(Invalid) = "Query.LockNotSupported",
    /// `resource, sort`
    NoComplexSortsWithKeysetPagination(Framework) = "Query.NoComplexSortsWithKeysetPagination",
    /// `resource, when`
    NoReadAction(Invalid) = "Query.NoReadAction",
    /// `resource, attribute`
    NoSuchQueryAttribute(Invalid) = "Query.NoSuchAttribute",
    /// `resource, field`
    NoSuchField(Invalid) = "Query.NoSuchField",
    /// `resource, key`
    NoSuchFilterPredicate(Invalid) = "Query.NoSuchFilterPredicate",
    /// `resource, function, arity, could_be_calculation?`
    NoSuchFunction(Invalid) = "Query.NoSuchFunction",
    /// `operator`
    NoSuchOperator(Invalid) = "Query.NoSuchOperator",
    /// `resource, relationship`
    NoSuchQueryRelationship(Invalid) = "Query.NoSuchRelationship",
    /// `primary_key, resource`
    NotFound(Invalid) = "Query.NotFound",
    /// `resource`
    ReadActionRequired(Invalid) = "Query.ReadActionRequired",
    ReadActionRequiresActor(Invalid) = "Query.ReadActionRequiresActor",
    /// `field, type, resource`
    QueryRequired(Invalid) = "Query.Required",
    /// `resource, field, reason, sortable_fields`. The reason is `type`, `to_many`,
    /// `unstable_storage` or `reference`.
    UnsortableField(Invalid) = "Query.UnsortableField",
    /// `resource, predicate, type`
    UnsupportedPredicate(Invalid) = "Query.UnsupportedPredicate",
    /// `resource, message`
    NoDataProvided(Framework) = "SimpleDataLayer.NoDataProvided",
    // Unknown
    /// `type, value, constraints, error`
    InvalidCastedValue(Unknown) = "Unknown.InvalidCastedValue",
    /// `type, value, constraints, error`
    InvalidStoredValue(Unknown) = "Unknown.InvalidStoredValue",
    /// `error, field, value`, and the message under `message`
    UnknownError(Unknown) = "Unknown.UnknownError",
}

/// The kinds that were turned into values, so that custom ones can be found by name.
static CUSTOM_KINDS: LazyLock<RwLock<HashMap<&'static str, ErrorKind>>> =
    LazyLock::new(Default::default);

impl ErrorKind {
    /// Finds a kind by its [name](ErrorKind::name), with or without the `Ash.Error.` in front, or by
    /// the last segment of the name when only one kind has it. Custom kinds are known after
    /// [`ErrorKind::register`].
    pub fn from_name(name: &str) -> Option<ErrorKind> {
        static BY_NAME: LazyLock<HashMap<&'static str, ErrorKind>> = LazyLock::new(|| {
            let mut kinds = HashMap::new();
            for kind in KINDS {
                let name = kind.name();
                kinds.insert(name, *kind);
                kinds.insert(name.trim_start_matches("Ash.Error."), *kind);
                let last = name.rsplit('.').next().unwrap_or(name);
                kinds.entry(last).or_insert(*kind);
            }
            kinds
        });
        BY_NAME.get(name).or(CUSTOM_KINDS.read().get(name)).copied()
    }
    /// Makes a custom kind available to [`ErrorKind::from_name`]. Kinds that are used in
    /// expressions are registered automatically.
    pub fn register(self) -> Self {
        if let ErrorKind::Custom(name, _) = self {
            CUSTOM_KINDS.write().insert(name, self);
        }
        self
    }
}
/// The name of the kind as an atom, for `error/2` in expressions.
impl From<ErrorKind> for Value {
    fn from(kind: ErrorKind) -> Self {
        Value::Atom(Atom::new(kind.register().name()))
    }
}
impl From<ErrorKind> for Expr {
    fn from(kind: ErrorKind) -> Self {
        Expr::Value(kind.into())
    }
}
