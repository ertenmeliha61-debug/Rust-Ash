//! Running generic actions.

use super::helpers::{
    apply_opts_load, end_transaction, peek_queued_notifications, restore_queued_notifications,
    set_context_and_get_opts, start_transaction, take_queued_notifications, warn_missed,
};
use crate::can::authorize_action_input;
use crate::data_layer::{self, Feature, TransactionReason};
use crate::error::to_error_class_for;
use crate::notifier::Notification;
use crate::resource::{Action, Resource};
use crate::tracer::{self, SpanType, telemetry};
use crate::types::{self, TypeLoadContext};
use crate::{ActionInput, AshError, Context, Domain, ErrorKind, Map, Opts, Result, Value, atom};
use std::sync::Arc;

/// Runs a generic action.
pub fn run(domain: Domain, input: ActionInput, opts: Opts) -> Result<Value> {
    if let Some(error) = input.to_error() {
        return Err(error);
    }
    let (input, opts) = set_context_and_get_opts(Some(domain), input, opts)?;
    let input = apply_opts_load(input, &opts);
    if let Some(error) = input.to_error() {
        return Err(error);
    }
    let action = input
        .action
        .clone()
        .ok_or_else(|| AshError::framework("the input was not built for an action"))?;
    let resource = input.resource;
    let metadata = || {
        Map::new()
            .with(atom!("domain"), domain)
            .with(atom!("resource"), resource)
            .with(atom!("resource_short_name"), resource.short_name())
            .with(atom!("actor"), opts.actor.clone())
            .with(atom!("tenant"), opts.tenant.clone())
            .with(atom!("action"), action.name)
            .with(atom!("authorize?"), opts.authorize)
    };
    let short_name = domain.short_name();
    let event = ["ash", short_name.as_str(), "action"];
    tracer::span(
        &opts.tracer,
        SpanType::Action,
        || domain.span_name(resource, action.name),
        metadata,
        || {
            telemetry::span(&event, metadata, || {
                let subject = input.clone();
                let run = || run_authorized(domain, input, &action, &opts);
                crate::writes::while_running(resource, action.name, run)
                    .map_err(|error| report_error(error, &subject, &action, &opts))
            })
        },
    )
}

fn report_error(error: AshError, input: &ActionInput, action: &Action, opts: &Opts) -> AshError {
    let errors = if input.handle_errors.is_some() {
        let mut input = input.clone();
        input.errors.clear();
        input.add_error(error).errors.into_iter().rev().collect()
    } else {
        vec![error]
    };
    let crumb = format!("Error returned from: {:?}.{}", input.resource, action.name);
    let error = match <[AshError; 1]>::try_from(errors) {
        Ok([error]) if error.is_class() => error,
        Ok([error]) => to_error_class_for(error, input.clone().into()),
        Err(errors) => to_error_class_for(errors, input.clone().into()),
    };
    let error = error.bread_crumb(crumb);
    for tracer in &opts.tracer {
        tracer.set_handled_error(&error);
    }
    error
}

fn run_authorized(
    domain: Domain,
    input: ActionInput,
    action: &Arc<Action>,
    opts: &Opts,
) -> Result<Value> {
    authorize_action_input(&input, opts.actor.as_ref())?;
    let load = input.clone();
    let result = input.run_around_transactions(&mut |input| {
        if action.transaction == Some(true) {
            run_with_transaction(input, action, opts)
        } else {
            run_without_transaction(input, action, opts)
        }
    })?;
    load_result(result, &load, action, domain, opts)
}

fn context_of(input: &ActionInput, opts: &Opts) -> Context {
    Context {
        actor: opts.actor.clone(),
        tenant: opts.tenant.clone(),
        as_of: opts.as_of.clone(),
        authorize: opts.authorize,
        tracer: opts.tracer.clone(),
        domain: input.domain,
        source_context: input.context.clone(),
        bulk: false,
        message: None,
    }
}

fn run_without_transaction(input: ActionInput, action: &Action, opts: &Opts) -> Result<Value> {
    let input = input.run_before_transactions()?;
    let result = run_with_hooks(input.clone(), action, opts).and_then(|(value, notifications)| {
        let missed = crate::notifier::notify(notifications);
        warn_missed(input.resource, action, &missed)?;
        Ok(value)
    });
    input.run_after_transactions(result)
}

/// Notifications of nested actions are sent when the transaction is over. They are forgotten when it is
/// rolled back, unless that is up to an action around this one.
struct Transaction {
    outermost: bool,
    queued: Vec<Notification>,
    finished: bool,
}
impl Drop for Transaction {
    fn drop(&mut self) {
        let goes_on = || std::thread::panicking() || crate::process::is_rolled_back();
        if !self.finished && (self.outermost || !goes_on()) {
            restore_queued_notifications(std::mem::take(&mut self.queued));
        }
        if self.outermost {
            end_transaction();
        }
    }
}

fn run_with_transaction(input: ActionInput, action: &Action, opts: &Opts) -> Result<Value> {
    let input = input.run_before_transactions()?;
    let mut transaction = Transaction {
        queued: peek_queued_notifications(),
        outermost: start_transaction(),
        // Without a transaction nothing is rolled back.
        finished: !data_layer::can(input.resource, Feature::Transact),
    };
    let mut resources: Vec<Resource> = action
        .touches_resources
        .iter()
        .map(|resource| resource.get())
        .filter(|resource| !data_layer::in_transaction(*resource))
        .collect();
    if !resources.contains(&input.resource) {
        resources.push(input.resource);
    }
    let data_layer_context = input.context.get_atom(atom!("data_layer"));
    let reason = TransactionReason {
        type_: atom!("generic"),
        metadata: Map::new()
            .with(atom!("resource"), input.resource)
            .with(atom!("action"), action.name)
            .with(atom!("actor"), opts.actor.clone()),
        tenant: input.tenant.clone(),
        data_layer_context: data_layer_context.and_then(Value::as_map).cloned().unwrap_or_default(),
    };
    let result = data_layer::transaction_with(&resources, None, &reason, Some(true), || {
        run_with_hooks(input.clone(), action, opts)
    });
    let result = result.and_then(|(value, mut notifications)| {
        transaction.finished = true;
        if transaction.outermost && opts.return_notifications != Some(true) {
            notifications.extend(take_queued_notifications());
        }
        let missed = crate::notifier::notify(notifications);
        warn_missed(input.resource, action, &missed)?;
        Ok(value)
    });
    drop(transaction);
    input.run_after_transactions(result)
}

fn run_with_hooks(
    input: ActionInput,
    action: &Action,
    opts: &Opts,
) -> Result<(Value, Vec<Notification>)> {
    let (input, mut notifications) = input.run_before_actions()?;
    let implementation = action.run.as_ref().ok_or_else(|| {
        AshError::framework(format!(
            "Generic action {:?}.{} has no implementation",
            input.resource, action.name
        ))
    })?;
    let result = implementation.run(&input, &context_of(&input, opts))?;
    let value = match action.returns {
        Some(_) => result.value,
        None if result.value.is_nil() => Value::Nil,
        None => {
            return Err(AshError::new(ErrorKind::InvalidReturnType).message(format!(
                "Invalid return from generic action {:?}.{}.\n\n\
                 Expected :ok or {{:error, error}}, got:\n\n{:?}\n",
                input.resource, action.name, result.value
            )));
        }
    };
    if action.returns.is_some() && value.is_nil() && !action.allow_nil {
        return Err(AshError::new(ErrorKind::InvalidReturnType).message(format!(
            "Generic action {:?}.{} returned nil, but allow_nil? is set to false. Either return a \
             value or set `allow_nil? true` on the action.\n",
            input.resource, action.name
        )));
    }
    check_result(&input, action, &value)?;
    notifications.extend(result.notifications);
    let hooks = input.after_action.len();
    let (value, input, notifications) = input.run_after_actions(value, notifications)?;
    // They can return something else.
    if hooks > 0 {
        check_result(&input, action, &value)?;
    }
    Ok((value, notifications))
}

/// Clients are told what an action returns, so it has to be that. When it is not, nothing that the action did in
/// a transaction stays.
fn check_result(input: &ActionInput, action: &Action, value: &Value) -> Result<()> {
    let Some(returns) = &action.returns else { return Ok(()) };
    match types::mismatch(returns, value, &action.constraints) {
        None => Ok(()),
        Some(problem) => Err(AshError::new(ErrorKind::InvalidReturnType).message(format!(
            "Generic action {:?}.{} did not return what it says: {problem}. Return a value of this \
             type, or change `returns` or its `constraints`.\n",
            input.resource, action.name
        ))),
    }
}

/// Loads what the input asks for on the result.
fn load_result(
    result: Value,
    input: &ActionInput,
    action: &Action,
    domain: Domain,
    opts: &Opts,
) -> Result<Value> {
    let Some(returns) = action.returns.as_ref().filter(|_| !result.is_nil()) else {
        return Ok(result);
    };
    if !types::can_load(returns, &action.constraints) {
        return Ok(result);
    }
    let context = TypeLoadContext {
        domain: Some(domain),
        actor: opts.actor.clone(),
        tenant: opts.tenant.clone(),
        authorize: opts.authorize,
        tracer: opts.tracer.clone(),
        shared: input
            .context
            .get_atom(atom!("shared"))
            .and_then(Value::as_map)
            .cloned()
            .unwrap_or_default(),
    };
    let loaded = types::load(returns, vec![result], &input.load, &action.constraints, &context)?;
    Ok(loaded.into_iter().next().unwrap_or(Value::Nil))
}
