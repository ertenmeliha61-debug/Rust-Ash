//! Emitting and delivering of signals.

use super::registry;
use super::*;
use crate::error::{AshError, ErrorKind};
use crate::resource::{ActionType, BulkStrategy};
use crate::tracer::telemetry;
use crate::types::TypedStructDef;
use crate::{ActionInput, BulkResult, FromValue, Keyword, Opts, Query, Scope, SubjectRef, atom};
use std::collections::{BTreeMap, BTreeSet};

/// Emits a signal, delivering it to its listeners.
///
/// Takes the changeset of a create, update or destroy action, or the input of a generic action.
/// It has to be called during the phase that the signal declares, by an action that declares the
/// signal with `emit ShopSignals, :order_placed, dynamic?: true`.
///
/// Every signal has a `signal_id`, a UUIDv7. Include it in the payload to set it yourself, for
/// example to emit the same signal again.
///
/// Listeners run with the actor, tenant, tracer and `authorize` setting of the emitting action,
/// unless the options say otherwise. The `context` option is merged into its shared context.
pub fn emit<'a>(
    subject: impl Into<SubjectRef<'a>>,
    module: impl Into<SignalsRef>,
    name: impl Into<Atom>,
    payload: impl Into<Map>,
    opts: impl Into<Opts>,
) -> Result<()> {
    emit_many(subject, module, name, vec![payload.into()], opts)
}
/// Emits a signal once for each payload, delivering them to the listeners together. Use it in the
/// batch callbacks of a change, with any of the changesets as the subject.
///
/// Every payload is cast before the signals are delivered, so an invalid payload emits nothing.
/// With the default delivery, each listener then handles every signal before the next one runs.
pub fn emit_many<'a>(
    subject: impl Into<SubjectRef<'a>>,
    module: impl Into<SignalsRef>,
    name: impl Into<Atom>,
    payloads: Vec<Map>,
    opts: impl Into<Opts>,
) -> Result<()> {
    let (subject, module, name) = (subject.into(), module.into(), name.into());
    let signal = fetch_signal(module, name)?;
    let (kind, phase) = match subject {
        SubjectRef::Changeset(changeset) => ("changeset", format!("{:?}", changeset.phase)),
        SubjectRef::ActionInput(input) => ("action input", format!("{:?}", input.phase)),
        SubjectRef::Query(_) => {
            return Err(AshError::framework("Read actions can not emit signals."));
        }
    };
    let action = subject.action();
    let declares =
        |emit: &crate::resource::Emit| emit.signal_module == module && emit.signal == name;
    if !action.is_some_and(|action| action.emits.iter().any(declares)) {
        return Err(AshError::framework(format!(
            "Action `{:?}` of {:?} does not emit `{name:?}` from {module:?}.\n\n\
             Declare it on the action:\n\n    emit {module:?}, {name:?}, dynamic?: true\n",
            action.map_or(Atom::new("nil"), |action| action.name),
            subject.resource()
        )));
    }
    let phase = crate::resource::info::underscore(&phase);
    if phase != signal.phase.as_str() {
        return Err(AshError::framework(format!(
            "Signal `{name:?}` from {module:?} can only be emitted during `:{}`, but the {kind} is \
             in `:{phase}`.",
            signal.phase.as_str()
        )));
    }
    let signals = cast_payloads(signal, payloads)?;
    let context = context(subject, module, signal, opts.into());
    signals.iter().for_each(|payload| announce(payload, &context));
    deliver(&registry::listeners(module, name), &signals, &context)
}

/// Delivers signals to their listeners without an action that emits them. For tests.
pub(super) fn react(
    module: SignalsRef,
    name: Atom,
    payloads: Vec<Map>,
    options: &testing::ReactOpts,
) -> Result<()> {
    let signal = fetch_signal(module, name)?;
    let mut listeners = registry::listeners(module, name);
    if let Some(only) = &options.only {
        listeners.retain(|listener| only.iter().any(|only| only.matches(listener)));
        if listeners.is_empty() {
            return Err(AshError::framework(format!(
                "No listener of `{name:?}` from {module:?} matches `only: {only:?}`."
            )));
        }
    }
    let signals = cast_payloads(signal, payloads)?;
    let opts = options.opts.clone().apply_scope();
    let context = DeliveryContext {
        signal_module: module,
        signal: signal.clone(),
        resource: None,
        action: None,
        actor: opts.actor,
        tenant: opts.tenant,
        authorize: opts.authorize,
        tracer: opts.tracer,
        source_context: opts.context.unwrap_or_default(),
        signal_path: vec![SignalPathEntry {
            signal_module: module.name(),
            signal: name,
            resource: None,
            action: None,
        }],
    };
    if options.inline {
        Inline.deliver(&signals, &listeners, &context)
    } else {
        deliver(&listeners, &signals, &context)
    }
}

fn fetch_signal(module: SignalsRef, name: Atom) -> Result<&'static Signal> {
    module
        .signal(name)
        .ok_or_else(|| AshError::framework(format!("{module:?} has no signal named `{name:?}`.")))
}
fn payload_type(signal: &Signal) -> Result<&TypeRef> {
    signal.struct_.as_ref().ok_or_else(|| {
        AshError::framework(format!("the module of signal `{:?}` was not built", signal.name))
    })
}
fn cast_payloads(signal: &Signal, payloads: Vec<Map>) -> Result<Vec<StructValue>> {
    let payload_struct = TypedStructDef::of(payload_type(signal)?)
        .ok_or_else(|| AshError::framework("the type of a signal is a typed struct"))?;
    let cast = |mut payload: Map| {
        if !payload.has_name(atom!("signal_id")) {
            payload.put(atom!("signal_id"), crate::uuid::generate_v7());
        }
        payload_struct.new_value(payload)
    };
    payloads.into_iter().map(cast).collect()
}
fn context(
    subject: SubjectRef<'_>,
    module: SignalsRef,
    signal: &Signal,
    opts: Opts,
) -> DeliveryContext {
    let opts = opts.apply_scope();
    let private = subject.private();
    let action = subject.action().map(|action| action.name);
    let shared = subject.context().get_atom(atom!("shared"));
    let shared = shared.map(|shared| Map::new().with(atom!("shared"), shared.clone()));
    // When the emitting action was started by a listener, its path leads to the new signal.
    let path = subject.context().get_atom(atom!("signal_path"));
    let mut signal_path = vec![SignalPathEntry {
        signal_module: module.name(),
        signal: signal.name,
        resource: Some(subject.resource()),
        action,
    }];
    signal_path.extend(path.map(load_signal_path).unwrap_or_default());
    DeliveryContext {
        signal_module: module,
        signal: signal.clone(),
        resource: Some(subject.resource()),
        action,
        actor: opts.actor.or_else(|| private.actor.clone()),
        tenant: opts.tenant.or_else(|| subject.tenant().cloned()),
        authorize: opts.authorize.or(private.authorize),
        tracer: if opts.tracer.is_empty() { private.tracer.clone() } else { opts.tracer },
        source_context: shared.unwrap_or_default().deep_merge(opts.context.unwrap_or_default()),
        signal_path,
    }
}
/// The telemetry event of an emitted signal.
fn announce(payload: &StructValue, context: &DeliveryContext) {
    testing::record(payload, context);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let measurements = crate::map! { system_time: now.map_or(0, |now| now.as_nanos() as u64) };
    telemetry::execute(&["ash", "signal", "emitted"], measurements, metadata(payload, context));
}
pub(super) fn metadata(payload: &StructValue, context: &DeliveryContext) -> Map {
    crate::map! {
        signal_module: context.signal_module.name(),
        name: context.signal.name,
        signal: payload.clone(),
        resource: context.resource,
        action: context.action,
        actor: context.actor.clone(),
        tenant: context.tenant.clone(),
    }
}
/// Calls each delivery once, with the listeners that use it with the same options.
fn deliver(
    listeners: &[Arc<SignalListener>],
    signals: &[StructValue],
    context: &DeliveryContext,
) -> Result<()> {
    let mut groups: Vec<(Value, Vec<Arc<SignalListener>>)> = vec![];
    for listener in listeners {
        let key = listener.delivery.key();
        match groups.iter_mut().find(|(other, _)| *other == key) {
            Some((_, group)) => group.push(listener.clone()),
            None => groups.push((key, vec![listener.clone()])),
        }
    }
    groups.iter().try_for_each(|(_, group)| group[0].delivery.deliver(signals, group, context))
}

impl Delivery for Inline {
    fn key(&self) -> Value {
        Value::atom("Ash.Signals.Delivery.Inline")
    }
    fn deliver(
        &self,
        signals: &[StructValue],
        listeners: &[Arc<SignalListener>],
        context: &DeliveryContext,
    ) -> Result<()> {
        listeners.iter().try_for_each(|l| run_listener(l, signals, context.to_opts()))
    }
}
impl DeliveryContext {
    /// The options to run listeners with, for [`run_listener`].
    pub fn to_opts(&self) -> Opts {
        Opts {
            actor: self.actor.clone(),
            tenant: self.tenant.clone(),
            authorize: self.authorize,
            tracer: self.tracer.clone(),
            context: self.context(),
            ..Opts::default()
        }
    }
}
impl Scope for DeliveryContext {
    fn actor(&self) -> Option<Value> {
        self.actor.clone()
    }
    fn tenant(&self) -> Option<Value> {
        self.tenant.clone()
    }
    fn context(&self) -> Option<Map> {
        let path = dump_path(&self.signal_path, Value::Atom);
        Some(self.source_context.clone().with(atom!("signal_path"), path))
    }
    fn tracer(&self) -> Option<Vec<TracerRef>> {
        Some(self.tracer.clone())
    }
    fn authorize(&self) -> Option<bool> {
        self.authorize
    }
}

/// Runs a listener for signals, which is what the default delivery does for each listener.
///
/// Deliveries that run listeners later, for example in a job, call this to run them the same way.
/// The `context` option should contain the `signal_path` of the delivery context.
pub fn run_listener(listener: &SignalListener, signals: &[StructValue], opts: Opts) -> Result<()> {
    let resource = resource_of(listener)?;
    match action_type(listener, resource)? {
        ActionType::Action if listener.batch => {
            run_generic(listener, resource, Value::from(signals), &opts)
        }
        ActionType::Action => signals
            .iter()
            .try_for_each(|s| run_generic(listener, resource, s.clone().into(), &opts)),
        ActionType::Create => {
            let inputs: Vec<Map> = signals.iter().map(|s| inputs(listener, resource, s)).collect();
            check(crate::bulk_create(inputs, resource, listener.action, bulk_opts(opts)))
        }
        ActionType::Read => Err(AshError::framework("Listeners can not run read actions.")),
        type_ => listener_queries(listener, signals, &opts)?.into_iter().try_for_each(|group| {
            let opts = bulk_opts(opts.clone()).strategy(&[
                BulkStrategy::Atomic,
                BulkStrategy::AtomicBatches,
                BulkStrategy::Stream,
            ]);
            check(if type_ == ActionType::Update {
                crate::bulk_update(group.query, listener.action, group.inputs, opts)
            } else {
                crate::bulk_destroy(group.query, listener.action, group.inputs, opts)
            })
        }),
    }
}
/// Signals that change the same records in the same way.
#[derive(Clone, Debug)]
pub struct ListenerQuery {
    /// Selects the records.
    pub query: Query,
    /// The input of the action.
    pub inputs: Map,
    pub signals: Vec<StructValue>,
}
/// The queries that select the records an update or destroy listener runs on. Signals are grouped
/// by the arguments they give the read action, and the inputs they give the action.
pub fn listener_queries(
    listener: &SignalListener,
    signals: &[StructValue],
    opts: &Opts,
) -> Result<Vec<ListenerQuery>> {
    let resource = resource_of(listener)?;
    let read_action = match listener.read_action {
        Some(name) => name,
        None => resource.require_primary_action(ActionType::Read)?.name,
    };
    let mut groups: BTreeMap<(Map, Map), Vec<StructValue>> = BTreeMap::new();
    for signal in signals {
        let key = (map_fields(&listener.args, signal), inputs(listener, resource, signal));
        groups.entry(key).or_default().push(signal.clone());
    }
    let query = |((args, inputs), signals): ((Map, Map), Vec<StructValue>)| {
        let query = Query::new(resource).for_read(read_action, args, opts.clone());
        if listener.get_by.is_empty() {
            return ListenerQuery { query, inputs, signals };
        }
        let filters: BTreeSet<Map> =
            signals.iter().map(|signal| map_fields(&listener.get_by, signal)).collect();
        let query = query.filter(crate::map! { or: Value::list(filters) });
        ListenerQuery { query, inputs, signals }
    };
    Ok(groups.into_iter().map(query).collect())
}
fn resource_of(listener: &SignalListener) -> Result<Resource> {
    Resource::lookup(listener.resource).ok_or_else(|| {
        AshError::new(ErrorKind::NoSuchResource)
            .with("resource", listener.resource)
            .message(format!("No such resource {}", listener.resource))
    })
}
fn action_type(listener: &SignalListener, resource: Resource) -> Result<ActionType> {
    let of_action = || resource.action(listener.action).map(|action| action.type_);
    listener.action_type.or_else(of_action).ok_or_else(|| {
        AshError::new(ErrorKind::NoSuchAction)
            .resource(resource)
            .with("action", listener.action)
            .message(format!("No such action {:?} for resource {resource:?}", listener.action))
    })
}
fn run_generic(
    listener: &SignalListener,
    resource: Resource,
    signal_or_signals: Value,
    opts: &Opts,
) -> Result<()> {
    let default = if listener.batch { atom!("signals") } else { atom!("signal") };
    let input = Map::new().with(listener.argument.unwrap_or(default), signal_or_signals);
    let input = ActionInput::for_action(resource, listener.action, input, opts.clone());
    crate::run_action(input, ()).map(drop)
}
/// Without `inputs`, every signal field with the same name as an input of the action, except for
/// `signal_id`, which is only set explicitly.
fn inputs(listener: &SignalListener, resource: Resource, signal: &StructValue) -> Map {
    if let Some(inputs) = &listener.inputs {
        return map_fields(inputs, signal);
    }
    let action_inputs = resource.action_inputs(listener.action);
    let is_input = |name: &Atom| *name != "signal_id" && action_inputs.contains(name);
    let fields = signal.fields.iter().filter(|(name, _)| is_input(name));
    fields.map(|(name, value)| (*name, value.clone())).collect()
}
fn map_fields(mapping: &[(Atom, Atom)], signal: &StructValue) -> Map {
    let value = |field: Atom| signal.get(field).cloned().unwrap_or(Value::Nil);
    mapping.iter().map(|(name, field)| (*name, value(*field))).collect()
}
fn bulk_opts(opts: Opts) -> Opts {
    opts.return_errors(true).stop_on_error(true).notify(true).return_records(false)
}
fn check(result: BulkResult) -> Result<()> {
    result.into_result().map(|_| ())
}

/// Dumps signals to maps that can be stored, for example in the arguments of a job. Load them again
/// with [`load`].
pub fn dump(
    module: SignalsRef,
    name: impl Into<Atom>,
    signals: &[StructValue],
) -> Result<Vec<Value>> {
    let type_ = TypeRef::array(payload_type(fetch_signal(module, name.into())?)?);
    let constraints = crate::types::init(&type_, Keyword::new())?;
    let dumped = crate::types::dump_to_embedded(&type_, signals.into(), &constraints)?;
    Ok(dumped.wrap_list())
}
/// Loads signals from what [`dump`] produced.
///
/// Fields that the signal no longer has are ignored, and a required field that is missing is an
/// error, so signals dumped by an older version of the program load if they are still valid.
pub fn load(
    module: SignalsRef,
    name: impl Into<Atom>,
    dumped: Vec<Value>,
) -> Result<Vec<StructValue>> {
    let type_ = TypeRef::array(payload_type(fetch_signal(module, name.into())?)?);
    let constraints = crate::types::init(&type_, Keyword::new())?;
    let signals = crate::types::cast_stored(&type_, dumped.into(), &constraints)?;
    let signals = crate::types::apply_constraints(&type_, signals, &constraints)?;
    signals.wrap_list().into_iter().map(StructValue::from_value).collect()
}
/// Dumps a signal path to a list of maps with strings, that can be stored. Load it again with
/// [`load_signal_path`].
pub fn dump_signal_path(path: &[SignalPathEntry]) -> Value {
    dump_path(path, Value::str)
}
fn dump_path(path: &[SignalPathEntry], name: impl Fn(Atom) -> Value) -> Value {
    let entry = |entry: &SignalPathEntry| {
        let fields = [
            ("signal_module", Some(entry.signal_module)),
            ("signal", Some(entry.signal)),
            ("resource", entry.resource.map(|resource| resource.name())),
            ("action", entry.action),
        ];
        let dump = |(field, value): (&str, Option<Atom>)| {
            (name(Atom::new(field)), value.map_or(Value::Nil, &name))
        };
        Value::map(fields.into_iter().map(dump).collect())
    };
    Value::list(path.iter().map(entry))
}
/// Loads a signal path from what [`dump_signal_path`] produced, or from the `signal_path` key of a
/// context. This creates atoms, so only load what comes from storage that you trust.
pub fn load_signal_path(dumped: &Value) -> Vec<SignalPathEntry> {
    let entry = |entry: &Value| {
        let name = |field: &str| entry.field(field).as_text().map(Atom::new);
        Some(SignalPathEntry {
            signal_module: name("signal_module")?,
            signal: name("signal")?,
            resource: name("resource").and_then(Resource::lookup),
            action: name("action"),
        })
    };
    dumped.as_list().unwrap_or_default().iter().filter_map(entry).collect()
}
