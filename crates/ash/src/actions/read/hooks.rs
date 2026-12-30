//! The hooks and the transaction of a read.

use crate::actions::helpers::{
    end_transaction, hook_span, notify_or_store, peek_queued_notifications,
    restore_queued_notifications, start_transaction,
};
use crate::config::LogLevel;
use crate::data_layer::{self, TransactionReason};
use crate::notifier::Notification;
use crate::query::QueryPhase;
use crate::tracer::SpanType;
use crate::{Map, Opts, Query, Record, Result, Value, atom, process};

pub(super) fn run_before_transaction(mut query: Query) -> Result<Query> {
    for hook in query.before_transaction.clone() {
        query =
            hook_span(&query.clone(), SpanType::BeforeTransaction, "before_transaction", || {
                hook(query)
            })?;
    }
    Ok(query)
}
pub(super) fn run_after_transaction(
    query: &Query,
    result: Result<Vec<Record>>,
) -> Result<Vec<Record>> {
    query.after_transaction.iter().fold(result, |result, hook| {
        hook_span(query, SpanType::AfterTransaction, "after_transaction", || hook(query, result))
    })
}

/// Runs the before action hooks until one of them makes the query invalid.
pub(super) fn run_before_action(mut query: Query) -> (Query, Vec<Notification>) {
    query.private.in_before_action = true;
    if query.before_action.is_empty() {
        return (query, vec![]);
    }
    query.phase = QueryPhase::BeforeAction;
    let loads: Vec<_> = query.load.keys().copied().collect();
    let mut notifications = vec![];
    for hook in query.before_action.clone() {
        let result = hook(query);
        query = result.subject;
        notifications.extend(result.notifications);
        if !query.valid {
            break;
        }
    }
    if !query.load.keys().eq(loads.iter()) {
        crate::config::log(
            LogLevel::Warn,
            &format!(
                "Cannot add load statements in before_action hooks on read actions.\n\n\
                 The load on resource {:?} was changed in a before_action hook.\n\n\
                 Before:\n{loads:?}\n\nAfter:\n{:?}\n\n\
                 Load statements added in before_action hooks are not supported and will be \
                 ignored. Use `prepare` to add loads to read actions instead.",
                query.resource,
                query.load.keys().collect::<Vec<_>>()
            ),
        );
    }
    query.phase = QueryPhase::Preparing;
    (query, notifications)
}

/// Runs the checks that authorizers have to do on the records.
pub fn run_authorize_results(query: &Query, records: Vec<Record>) -> Result<Vec<Record>> {
    if query.authorize_results.is_empty() {
        return Ok(records);
    }
    let mut query = query.clone();
    query.phase = QueryPhase::AfterAction;
    query.authorize_results.iter().try_fold(records, |records, check| check(&query, records))
}
pub(super) fn run_after_action(
    query: &Query,
    mut records: Vec<Record>,
) -> Result<(Vec<Record>, Vec<Notification>)> {
    let mut notifications = vec![];
    if !query.after_action.is_empty() {
        let mut query = query.clone();
        query.phase = QueryPhase::AfterAction;
        for hook in &query.after_action {
            let result = hook(&query, records)?;
            records = result.value;
            notifications.extend(result.notifications);
        }
    }
    Ok((records, notifications))
}

/// Notifications of nested actions are sent when the outermost action is done.
pub(super) struct NotificationScope {
    pub send: bool,
    queued: Vec<Notification>,
    /// What happened in the scope was rolled back.
    failed: bool,
}
impl NotificationScope {
    pub fn start() -> Self {
        let queued = peek_queued_notifications();
        NotificationScope { send: start_transaction(), queued, failed: false }
    }
}
impl Drop for NotificationScope {
    fn drop(&mut self) {
        let panicking = std::thread::panicking();
        if self.failed && !process::is_rolled_back() || (self.failed || panicking) && self.send {
            restore_queued_notifications(std::mem::take(&mut self.queued));
        }
        if self.send {
            end_transaction();
            if !panicking {
                notify_or_store(vec![], true);
            }
        }
    }
}

/// Runs the part of a read that talks to the data layer: in a transaction when the action asks for
/// one, or with the timeout of the query. An error rolls back a transaction that was started for the
/// read. `run` is told whether to send notifications.
pub(super) fn in_transaction<T: Send + 'static>(
    query: &Query,
    opts: &Opts,
    run: impl Fn(bool) -> Result<T> + Send + 'static,
) -> Result<T> {
    let action = query.action.as_deref();
    let name = format!("{:?}.{}", query.resource, action.map_or("", |a| a.name.as_str()));
    let mut scope = NotificationScope::start();
    let send = scope.send;
    if let Some(action) = action.filter(|a| a.transaction == Some(true)) {
        let mut resources = vec![query.resource];
        resources.extend(action.touches_resources.iter().map(|r| r.get()));
        let data_layer_context = query.context.get_atom(atom!("data_layer"));
        let reason = TransactionReason {
            type_: atom!("read"),
            metadata: Map::new()
                .with(atom!("resource"), query.resource)
                .with(atom!("action"), action.name),
            tenant: query.tenant.clone(),
            data_layer_context: data_layer_context
                .and_then(Value::as_map)
                .cloned()
                .unwrap_or_default(),
        };
        let opens = data_layer::opens_transaction(&resources);
        let result = data_layer::transaction(&resources, query.timeout, &reason, || run(send));
        scope.failed = result.is_err() && opens;
        return result;
    }
    process::task_with_timeout(query.resource, query.timeout, &name, &opts.tracer, move || {
        run(send)
    })
}
