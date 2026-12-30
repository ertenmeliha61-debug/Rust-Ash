//! Global configuration, the counterpart of `config :ash, ..`.

use crate::policy::PrivateFields;
use crate::tracer::TracerRef;
use crate::types::TypeRef;
use crate::{Atom, DomainRef};
use parking_lot::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};

/// What happens when notifications can not be delivered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MissedNotifications {
    Ignore,
    Warn,
    Raise,
}
/// How the length of strings is counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LengthCount {
    /// What a reader sees as one character. Does not limit the size of a value.
    Graphemes,
    /// Unicode code points, as databases count.
    Codepoints,
    Bytes,
}

/// Receives messages with their level.
pub type Logger = Arc<dyn Fn(LogLevel, &str) + Send + Sync>;

/// Every setting. Change it at startup, with [`set`] or [`update`].
#[derive(Clone)]
pub struct Config {
    /// The domains of the application, for tools that need to find everything.
    pub domains: Vec<DomainRef>,
    /// Whether a relationship that may not be read becomes a `ForbiddenField` by default, instead of
    /// failing the request.
    pub allow_forbidden_field_for_relationships_by_default: bool,
    /// Whether updates and destroys that can not be done atomically are errors, unless the action says
    /// otherwise.
    pub require_atomic_by_default: bool,
    /// Whether bulk actions return errors and stop at the first one by default. Recommended.
    pub bulk_actions_default_to_errors: bool,
    /// Whether an error that a function in a transaction returns rolls it back.
    pub transaction_rollback_on_error: bool,
    /// The type of a page that was only asked for with a limit.
    pub default_page_type: crate::page::PageType,
    /// Whether records have a keyset in their metadata even when they are not read as a page, which is
    /// expensive. Turning it off is recommended.
    pub show_keysets_for_all_actions: bool,
    /// Encrypts and signs keysets, so that clients can neither read nor make them. Recommended.
    pub keyset_signing_secret: Option<Vec<u8>>,
    /// Whether the values in keysets count as they are without a signing secret, as in Ash for Elixir.
    /// When an application sorts by a field that is hidden on some records, a client can then find out
    /// the hidden values, by asking for the records after a value that it has put into a keyset. By
    /// default, such values only count as far as other records show them.
    pub trust_unsigned_keysets: bool,
    /// The longest keyset that is accepted without a signing secret.
    pub max_keyset_byte_size: usize,
    /// Whether loading on records also loads what the primary read action loads.
    pub keep_read_action_loads_when_loading: bool,
    /// Whether after action hooks of queries run in the order they were added, instead of the other way
    /// around. Recommended.
    pub read_action_after_action_hooks_in_order: bool,
    /// Whether `require_atomic?` is true for actions made by `defaults`. Recommended.
    pub default_actions_require_atomic: bool,
    /// The type of the attributes that `belongs_to` adds.
    pub default_belongs_to_type: TypeRef,
    /// How `max_length` and friends count, unless they say so with `length_count`.
    pub default_string_length_count: LengthCount,
    /// Additional short names for types.
    pub custom_types: Vec<(Atom, TypeRef)>,
    /// Types that overload operators for expressions.
    pub known_types: Vec<TypeRef>,
    /// Additional functions for expressions.
    pub custom_expressions: Vec<&'static dyn crate::expr::CustomExpression>,
    /// Pairs of types that relationships may connect, although they are different.
    pub compatible_foreign_key_types: Vec<(TypeRef, TypeRef)>,
    /// Receives the spans of all actions, see [`crate::tracer`].
    pub tracer: Vec<TracerRef>,
    /// Do everything in the calling thread. Useful for tests with a database transaction. Timeouts only
    /// have an effect then when the transactions of the data layer have a deadline.
    pub disable_async: bool,
    /// What happens to notifications that can not be sent, because an action ran inside of a transaction
    /// that Ash did not start.
    pub missed_notifications: MissedNotifications,
    /// Show sensitive values when things are printed. Only for development.
    pub show_sensitive: bool,
    /// Leave sensitive values out of the errors of validations. Recommended.
    pub redact_sensitive_values_in_errors: bool,
    /// Whether errors of policies explain how the policies were evaluated. Not for production.
    pub show_policy_breakdowns: bool,
    /// Logs a breakdown of every forbidden request at this level.
    pub log_policy_breakdowns: Option<LogLevel>,
    /// Logs a breakdown of every authorized request at this level.
    pub log_successful_policy_breakdowns: Option<LogLevel>,
    /// Whether reads that can not return anything are forbidden, instead of returning nothing.
    pub no_filter_static_forbidden_reads: bool,
    /// Whether policies with `access_type :filter` ignore manual checks that can not be decided
    /// without data, as soon as anything else in them becomes a filter. This is what Ash for Elixir
    /// does. Such policies allow more than they say, so by default the records are checked.
    pub ignore_undecided_manual_checks: bool,
    /// Whether attributes that field policies hide stay on the records of a read when a calculation or
    /// a relationship needs them, but the query does not select them, as in Ash for Elixir.
    pub show_hidden_dependencies: bool,
    /// What field policies do with private fields, unless the resource says so with `private_fields`.
    pub private_fields_policy: PrivateFields,
    /// Log everything that is published by [`crate::notifier::pub_sub`].
    pub pub_sub_debug: bool,
    /// Whether `:uuid_v7` also accepts other UUIDs.
    pub match_v4_uuids_in_uuid_v7: bool,
    /// Warn about resources that their domain does not list.
    pub validate_domain_resource_inclusion: bool,
    /// Warn about domains that are not in [`Config::domains`].
    pub validate_domain_config_inclusion: bool,
    /// Warn when hooks that should run outside of a transaction run inside of one.
    pub warn_on_transaction_hooks: bool,
    /// Whether `on_match: {:destroy, :action}` also destroys the related record of a many to many
    /// relationship. Recommended.
    pub many_to_many_destroy_destination_on_match: bool,
    /// Whether embedded resources know the record that they belong to by default, which takes memory.
    pub include_embedded_source_by_default: bool,
    /// Names of changes, validations and preparations known to work with temporal resources.
    pub temporal_safe: Vec<Atom>,
    /// How many of the last predicates of a filter are looked at to simplify what is added to it.
    pub max_simplification_depth: usize,
    /// How deeply input may be nested: filters from input, the values of attributes and arguments,
    /// and everything that is deserialized to a [`Value`](crate::Value). Each list or map counts, and so
    /// does each relationship on the way to a field that is sorted by. Input that nests deeper is
    /// invalid. The default is as deep as `serde_json` reads JSON. A higher limit needs threads with
    /// more stack than they have by default.
    pub max_input_depth: usize,
    /// Messages below this level are not given to the logger.
    pub log_level: LogLevel,
    /// Receives warnings and policy logs. Defaults to standard error.
    pub logger: Logger,
}
/// How important a message is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            domains: vec![],
            allow_forbidden_field_for_relationships_by_default: false,
            require_atomic_by_default: true,
            bulk_actions_default_to_errors: false,
            transaction_rollback_on_error: false,
            default_page_type: crate::page::PageType::Offset,
            show_keysets_for_all_actions: true,
            keyset_signing_secret: None,
            trust_unsigned_keysets: false,
            max_keyset_byte_size: 10_240,
            keep_read_action_loads_when_loading: true,
            read_action_after_action_hooks_in_order: false,
            default_actions_require_atomic: false,
            default_belongs_to_type: TypeRef::from("uuid"),
            default_string_length_count: LengthCount::Codepoints,
            custom_types: vec![],
            known_types: vec![],
            custom_expressions: vec![],
            compatible_foreign_key_types: vec![],
            tracer: vec![],
            disable_async: false,
            missed_notifications: MissedNotifications::Warn,
            show_sensitive: false,
            redact_sensitive_values_in_errors: false,
            show_policy_breakdowns: false,
            log_policy_breakdowns: None,
            log_successful_policy_breakdowns: None,
            no_filter_static_forbidden_reads: true,
            ignore_undecided_manual_checks: false,
            show_hidden_dependencies: false,
            private_fields_policy: PrivateFields::Show,
            pub_sub_debug: false,
            match_v4_uuids_in_uuid_v7: false,
            validate_domain_resource_inclusion: true,
            validate_domain_config_inclusion: true,
            warn_on_transaction_hooks: true,
            many_to_many_destroy_destination_on_match: false,
            include_embedded_source_by_default: true,
            temporal_safe: vec![],
            max_simplification_depth: 50,
            max_input_depth: 128,
            log_level: LogLevel::Info,
            logger: Arc::new(|level, message| eprintln!("[ash] {level:?}: {message}")),
        }
    }
}

static CONFIG: LazyLock<RwLock<Arc<Config>>> =
    LazyLock::new(|| RwLock::new(Arc::new(Config::default())));

static HAS_KNOWN_TYPES: AtomicBool = AtomicBool::new(false);
fn store(guard: &mut Arc<Config>, config: Config) {
    HAS_KNOWN_TYPES.store(!config.known_types.is_empty(), Ordering::Relaxed);
    *guard = Arc::new(config);
}
/// Whether types that may overload operators are configured.
pub(crate) fn has_known_types() -> bool {
    HAS_KNOWN_TYPES.load(Ordering::Relaxed)
}

/// The current configuration.
pub fn get() -> Arc<Config> {
    CONFIG.read().clone()
}
/// Replaces all settings.
pub fn set(config: Config) {
    store(&mut CONFIG.write(), config);
}
/// Changes some settings.
pub fn update(f: impl FnOnce(&mut Config)) {
    let mut guard = CONFIG.write();
    let mut config = (**guard).clone();
    f(&mut config);
    store(&mut guard, config);
}
pub(crate) fn show_sensitive() -> bool {
    CONFIG.read().show_sensitive
}
pub(crate) fn max_input_depth() -> usize {
    CONFIG.read().max_input_depth
}
/// Writes to the configured logger.
pub fn log(level: LogLevel, message: &str) {
    let config = get();
    if level >= config.log_level {
        (config.logger)(level, message)
    }
}
/// [`log`] for messages that are only worth building when they are logged.
pub fn log_with(level: LogLevel, message: impl FnOnce() -> String) {
    let config = get();
    if level >= config.log_level {
        (config.logger)(level, &message())
    }
}
