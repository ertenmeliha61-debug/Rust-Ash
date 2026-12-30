//! The runtime behind code interfaces: functions generated from `define`.
//!
//! A generated function passes its arguments on to [`call`], [`call_many`], [`subject`] or
//! [`can`], together with an [`InterfaceConfig`]. What it works on is a [`Reference`]: update and
//! destroy functions take a record, a changeset, an identifier, a query, or a list of records.

use crate::can::{CanOutcome, can_outcome};
use crate::changeset::Initial;
use crate::data_layer::Feature;
use crate::error::{AshError, ErrorKind, to_error_class};
use crate::gettext::error_message;
use crate::notifier::Notification;
use crate::opts::StreamStrategy;
use crate::page::{PageOpts, Results};
use crate::resource::info::Field;
use crate::resource::{
    Action, ActionType, AuthorizeWith, BulkStrategy, CalculationInterface, CalculationInterfaceArg,
    CustomInput, Interface, InterfaceArg,
};
use crate::types::Atomic;
use crate::{
    ActionInput, Atom, BulkResult, BulkStatus, BulkTarget, Changeset, Domain, Expr, Keyword, Map,
    Opts, Query, Record, Resource, Result, Subject, TypeRef, Value,
};
use std::fmt;
use std::sync::Arc;

/// The definition a generated function calls.
#[derive(Clone)]
pub struct InterfaceConfig {
    pub domain: Option<Domain>,
    pub resource: Resource,
    pub interface: Interface,
}
/// The first argument of update and destroy functions.
#[derive(Clone, Debug)]
pub enum Reference {
    Record(Box<Record>),
    Changeset(Box<Changeset>),
    Query(Box<Query>),
    /// A primary key or identity.
    Id(Value),
    /// Several records or identifiers, for a bulk action.
    Many(Vec<Value>),
    /// No reference: uses `get_by`, or the query option.
    None,
}
impl From<Record> for Reference {
    fn from(value: Record) -> Self {
        Reference::Record(Box::new(value))
    }
}
impl From<&Record> for Reference {
    fn from(value: &Record) -> Self {
        Reference::Record(Box::new(value.clone()))
    }
}
impl From<Changeset> for Reference {
    fn from(value: Changeset) -> Self {
        Reference::Changeset(Box::new(value))
    }
}
impl From<Query> for Reference {
    fn from(value: Query) -> Self {
        Reference::Query(Box::new(value))
    }
}
impl From<Vec<Record>> for Reference {
    fn from(value: Vec<Record>) -> Self {
        Reference::Many(value.into_iter().map(Value::from).collect())
    }
}
impl From<Results> for Reference {
    fn from(value: Results) -> Self {
        Reference::from(value.into_records())
    }
}
/// Records and lists are recognized; everything else is an identifier.
impl From<Value> for Reference {
    fn from(value: Value) -> Self {
        match value {
            Value::Record(record) => Reference::from(Arc::unwrap_or_clone(record)),
            Value::List(items) => Reference::Many(Arc::unwrap_or_clone(items)),
            id => Reference::Id(id),
        }
    }
}
impl From<&Value> for Reference {
    fn from(value: &Value) -> Self {
        Reference::from(value.clone())
    }
}
impl From<Map> for Reference {
    fn from(value: Map) -> Self {
        Reference::Id(value.into())
    }
}
impl From<&str> for Reference {
    fn from(value: &str) -> Self {
        Reference::Id(value.into())
    }
}
impl From<String> for Reference {
    fn from(value: String) -> Self {
        Reference::Id(value.into())
    }
}
impl From<i64> for Reference {
    fn from(value: i64) -> Self {
        Reference::Id(value.into())
    }
}
impl From<::uuid::Uuid> for Reference {
    fn from(value: ::uuid::Uuid) -> Self {
        Reference::Id(value.into())
    }
}

macro_rules! identifier {
    ($($t:ty),*) => {$(
        impl From<$t> for Reference {
            fn from(value: $t) -> Self { Reference::Id(value.into()) }
        }
    )*};
}
identifier!(&String, &Map, i32, u32, u64, i128);
macro_rules! identifiers {
    ($($t:ty),*) => {$(
        impl From<$t> for Reference {
            fn from(value: $t) -> Self { Reference::from(Value::from(value)) }
        }
    )*};
}
identifiers!(Vec<Value>, Vec<&str>, Vec<String>, Vec<Map>, &[Record], &[Value]);
/// The marker types of `resource!`: all records of the resource.
impl<T: crate::ResourceModule> From<T> for Reference {
    fn from(_: T) -> Self {
        Reference::from(Query::new(T::resource()))
    }
}

/// What a generated function returns. Generated functions convert it to the type that fits.
pub enum InterfaceResult {
    None,
    Record(Record),
    Records(Results),
    /// The `stream` option of read functions.
    Stream(Box<dyn Iterator<Item = Result<Record>> + Send>),
    Value(Value),
    Bulk(BulkResult),
}
impl fmt::Debug for InterfaceResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InterfaceResult::None => f.write_str("None"),
            InterfaceResult::Record(record) => write!(f, "Record({record:?})"),
            InterfaceResult::Records(records) => write!(f, "Records({records:?})"),
            InterfaceResult::Stream(_) => f.write_str("Stream(..)"),
            InterfaceResult::Value(value) => write!(f, "Value({value:?})"),
            InterfaceResult::Bulk(result) => write!(f, "Bulk({result:?})"),
        }
    }
}
impl InterfaceResult {
    fn unexpected<T>(self, expected: &str) -> Result<T> {
        let message = format!("expected the code interface function to return {expected}");
        Err(match self {
            // Bulk results already say what went wrong.
            InterfaceResult::Bulk(BulkResult { errors: Some(errors), .. })
                if !errors.is_empty() =>
            {
                to_error_class(errors)
            }
            other => AshError::framework(format!("{message}, got: {other:?}")),
        })
    }
    /// A single record, or nothing.
    pub fn into_optional_record(self) -> Result<Option<Record>> {
        match self {
            InterfaceResult::Record(record) => Ok(Some(record)),
            InterfaceResult::None => Ok(None),
            other => other.unexpected("a record"),
        }
    }
    pub fn into_record(self) -> Result<Record> {
        match self {
            InterfaceResult::Record(record) => Ok(record),
            other => other.unexpected("a record"),
        }
    }
    pub fn into_records(self) -> Result<Results> {
        match self {
            InterfaceResult::Records(records) => Ok(records),
            InterfaceResult::Stream(records) => {
                records.collect::<Result<Vec<Record>>>().map(Results::List)
            }
            InterfaceResult::Bulk(BulkResult { records: Some(records), errors, .. })
                if errors.as_ref().is_none_or(Vec::is_empty) =>
            {
                Ok(Results::List(records))
            }
            // Domains do not see that an action returns one record.
            InterfaceResult::Record(record) => Ok(Results::List(vec![record])),
            InterfaceResult::None => Ok(Results::List(vec![])),
            other => other.unexpected("records"),
        }
    }
    /// The records of a read, one after the other.
    pub fn into_stream(self) -> Result<Box<dyn Iterator<Item = Result<Record>> + Send>> {
        match self {
            InterfaceResult::Stream(records) => Ok(records),
            other => Ok(Box::new(other.into_records()?.into_iter().map(Ok))),
        }
    }
    /// The result of a generic action, or the record or records as a value.
    pub fn into_value(self) -> Result<Value> {
        Ok(match self {
            InterfaceResult::None => Value::Nil,
            InterfaceResult::Value(value) => value,
            InterfaceResult::Record(record) => record.into(),
            InterfaceResult::Records(records) => records.into_records().into(),
            other => return other.unexpected("a value"),
        })
    }
    /// The result of a generic action with a name that ends in `?`. `nil` is `false`.
    pub fn into_bool(self) -> Result<bool> {
        self.into_value().and_then(predicate)
    }
    pub fn into_bulk(self) -> Result<BulkResult> {
        match self {
            InterfaceResult::Bulk(result) => Ok(result),
            InterfaceResult::Record(record) => {
                Ok(BulkResult { records: Some(vec![record]), ..BulkResult::success() })
            }
            InterfaceResult::None => Ok(BulkResult::success()),
            other => other.unexpected("a bulk result"),
        }
    }
}

/// The result of a function whose name ends in `?`.
pub fn predicate(value: Value) -> Result<bool> {
    match value {
        Value::Bool(value) => Ok(value),
        Value::Nil => Ok(false),
        value => Err(AshError::framework(format!(
            "code interfaces with a name that ends in `?` have to return a boolean, got: {value:?}"
        ))),
    }
}

/// Runs the function of an interface. `args` are the positional arguments by name.
pub fn call(
    config: &InterfaceConfig,
    reference: impl Into<Reference>,
    args: Map,
    params: Map,
    opts: Opts,
) -> Result<InterfaceResult> {
    call_returning_notifications(config, reference, args, params, opts).map(|(result, _)| result)
}
/// [`call`] that also returns the notifications of the action, when the `return_notifications`
/// option is set.
pub fn call_returning_notifications(
    config: &InterfaceConfig,
    reference: impl Into<Reference>,
    args: Map,
    params: Map,
    opts: Opts,
) -> Result<(InterfaceResult, Vec<Notification>)> {
    let mut call = Call::prepare(config, args, params, opts)?;
    match call.action.type_ {
        ActionType::Read => call.read().map(|result| (result, vec![])),
        ActionType::Action => {
            let input = call.action_input();
            let value = crate::run_action(input, call.opts)?;
            Ok((InterfaceResult::Value(value), vec![]))
        }
        ActionType::Create => {
            let changeset = call.create_changeset()?;
            call.opts.bulk_options = None;
            let (record, notifications) =
                crate::create_returning_notifications(changeset, call.opts)?;
            Ok((InterfaceResult::Record(record), notifications))
        }
        ActionType::Update | ActionType::Destroy => match call.target(reference.into())? {
            Target::Changeset(changeset) => call.run_changeset(*changeset),
            Target::Bulk(method, target) => call.run_bulk(method, target),
        },
    }
}
/// Runs a bulk create with several inputs.
pub fn call_many(
    config: &InterfaceConfig,
    args: Map,
    params: Vec<Map>,
    opts: Opts,
) -> Result<InterfaceResult> {
    let mut call = Call::prepare(config, Map::new(), Map::new(), opts)?;
    if call.action.type_ != ActionType::Create {
        return Err(AshError::framework(format!(
            "{} can not be called with a list of inputs: only create actions can",
            config.interface.name
        )));
    }
    call.errors.clear();
    let mut inputs = Vec::with_capacity(params.len());
    for params in params {
        let (params, errors) = call.input(params.merge(args.clone()))?;
        call.errors.extend(errors);
        inputs.push(params);
    }
    if !call.errors.is_empty() {
        return Ok(InterfaceResult::Bulk(failed(std::mem::take(&mut call.errors))));
    }
    let subject_opts = call.take_subject_opts();
    let bulk_options = call.opts.bulk_options.take().map(|opts| *opts).unwrap_or_default();
    let mut bulk_opts = bulk_options.or(call.opts.notify(true)).or(subject_opts);
    bulk_opts.changeset = None;
    let result = crate::bulk_create(inputs, config.resource, call.action.name, bulk_opts);
    Ok(InterfaceResult::Bulk(result))
}
/// The query, changeset or input that [`call`] would run. When an update or destroy would not work
/// on a single record, that is the query for the records.
pub fn subject(
    config: &InterfaceConfig,
    reference: impl Into<Reference>,
    args: Map,
    params: Map,
    opts: Opts,
) -> Result<Subject> {
    let mut call = Call::prepare(config, args, params, opts)?;
    let load = call.opts.load.take().unwrap_or_default();
    Ok(match call.action.type_ {
        ActionType::Read => call.read_query()?.load(load).into(),
        ActionType::Action => call.action_input().load(load).into(),
        ActionType::Create => call.create_changeset()?.load(load).into(),
        ActionType::Update | ActionType::Destroy => match call.target(reference.into())? {
            Target::Changeset(changeset) => changeset.load(load).into(),
            Target::Bulk(_, BulkTarget::Query(query)) => query.load(load).into(),
            Target::Bulk(..) => {
                return Err(AshError::framework(format!(
                    "{} needs a record, changeset, query or identifier to build a changeset",
                    config.interface.name
                )));
            }
        },
    })
}
/// Whether the actor may run the function. A `nil` actor together with the `scope` option stands for
/// the actor of the scope.
pub fn can(
    config: &InterfaceConfig,
    actor: Value,
    reference: impl Into<Reference>,
    args: Map,
    params: Map,
    opts: Opts,
) -> Result<CanOutcome> {
    let (actor, mut opts) = crate::can::resolve_scope(actor, opts);
    opts.actor = Some(actor.clone());
    // Default options are for running the function, not for checking it.
    let mut config = config.clone();
    config.interface.default_options = None;
    let mut call = Call::prepare(&config, args, params, opts)?;
    let shared = Opts {
        tenant: call.opts.tenant.clone(),
        as_of: call.opts.as_of.clone(),
        context: call.opts.context.clone(),
        ..Opts::default()
    };
    let subject: Subject = match call.action.type_ {
        ActionType::Read => call.read_query()?.into(),
        ActionType::Action => call.action_input().into(),
        ActionType::Create => call.create_changeset()?.into(),
        ActionType::Update | ActionType::Destroy => match call.target(reference.into())? {
            Target::Changeset(changeset) => (*changeset).into(),
            Target::Bulk(Method::Query, BulkTarget::Query(query)) => {
                let opts = call.opts.clone().or(shared);
                return can_atomically(*query, &call, actor, opts);
            }
            Target::Bulk(..) => {
                return Err(AshError::framework(format!(
                    "can_{} does not support a list or an identifier as input.",
                    config.interface.name
                )));
            }
        },
    };
    can_outcome(subject.into(), actor, call.opts.or(shared))
}

/// Checks an update or destroy of the records of a query: the actor has to be able to read them,
/// and to run the action.
fn can_atomically(
    query: Query,
    call: &Call<'_>,
    actor: Value,
    mut opts: Opts,
) -> Result<CanOutcome> {
    let action_opts = Opts {
        tenant: opts.tenant.clone(),
        as_of: opts.as_of.clone(),
        authorize: opts.authorize,
        tracer: opts.tracer.clone(),
        context: opts.context.clone(),
        skip_unknown_inputs: opts.skip_unknown_inputs.clone(),
        actor: Some(actor.clone()),
        ..Opts::default()
    };
    let resource = query.resource;
    let query = if query.validated_for_action.is_some() {
        query
    } else {
        let read = resource.require_primary_action(ActionType::Read)?;
        query.for_read(read.name, Map::new(), action_opts.clone())
    };
    let action = call.action;
    let changeset = match Changeset::fully_atomic(
        resource,
        action,
        call.params.clone(),
        action_opts.clone(),
    )? {
        Atomic::Atomic(changeset) => changeset,
        Atomic::NotAtomic(_) => match opts.data.take().as_deref() {
            Some([record]) => {
                Changeset::for_action(record, action.name, call.params.clone(), action_opts)
            }
            _ => {
                return Err(AshError::framework(format!(
                    "The action {} could not be done atomically with the provided inputs.\n\
                     You must pass the `data` option, containing a single record you are checking \
                     for authorization.\n",
                    action.name
                )));
            }
        },
    };
    let mut query_opts = opts.clone();
    query_opts.return_forbidden_error = Some(true);
    query_opts.maybe_is = Some(false.into());
    query_opts.atomic_changeset = Some(Box::new(changeset.clone()));
    query_opts.filter_with = Some(AuthorizeWith::Filter);
    query_opts.alter_source = Some(true);
    query_opts.no_check = Some(true);
    match can_outcome(query.into(), actor.clone(), query_opts)? {
        CanOutcome::Yes(_) => can_outcome(changeset.into(), actor, opts),
        denied => Ok(denied),
    }
}

/// Runs a calculation interface.
pub fn calculate(
    domain: Option<Domain>,
    resource: Resource,
    interface: &CalculationInterface,
    args: Map,
    opts: Opts,
) -> Result<Value> {
    let definition = resource.calculation(interface.calculation).ok_or_else(|| {
        AshError::framework(format!(
            "No calculation called `{}` found on resource {resource:?}",
            interface.calculation
        ))
    })?;
    let argument_default = |name: Atom| {
        let argument = definition.arguments.iter().find(|argument| argument.name == name)?;
        argument.default.as_ref().map(|default| default.resolve())
    };
    let attribute_default =
        |name: Atom| resource.attribute(name)?.default.as_ref().map(|default| default.resolve());
    let mut opts = opts;
    let mut refs = opts.refs.take().unwrap_or_default();
    let mut arguments = opts.args.take().unwrap_or_default();
    // An argument and a reference may have the same name.
    let given = |kind: &str, name: Atom| {
        args.get_name(&*format!("{kind}:{name}")).or_else(|| args.get_name(name)).cloned()
    };
    for arg in &interface.args {
        let (arg, own_default) = match arg {
            CalculationInterfaceArg::Optional(inner) => (&**inner, None),
            CalculationInterfaceArg::OptionalWithDefault(inner, default) => {
                (&**inner, Some(default))
            }
            arg => (arg, None),
        };
        let or_default = |given: Option<Value>, default: Option<Value>| {
            given.or_else(|| own_default.cloned()).or(default).unwrap_or(Value::Nil)
        };
        // The calculation knows the defaults of its arguments, which are not checked like input.
        let mut put_argument = |name: Atom, given: Option<Value>| {
            if let Some(value) = given.or_else(|| own_default.cloned()) {
                arguments.put(name, value);
            }
        };
        match arg {
            CalculationInterfaceArg::Name(name) => {
                let default = argument_default(*name).or_else(|| attribute_default(*name));
                let value = args.get_name(*name).cloned();
                put_argument(*name, value.clone());
                refs.put(*name, or_default(value, default));
            }
            CalculationInterfaceArg::Arg(name) => put_argument(*name, given("arg", *name)),
            CalculationInterfaceArg::Ref(name) => {
                let value = or_default(given("ref", *name), attribute_default(*name));
                refs.put(*name, value);
            }
            CalculationInterfaceArg::Record => {
                let record = args.get_name("_record").or_else(|| args.get_name("record"));
                opts.record = record.and_then(Value::as_record).cloned().map(Box::new);
            }
            CalculationInterfaceArg::Optional(_)
            | CalculationInterfaceArg::OptionalWithDefault(..) => {}
        }
    }
    let arity = interface.args.len() + 1;
    let function = format!("{resource:?}.{}/{arity}", interface.calculation);
    reject_excluded(&arguments, &interface.exclude_inputs, &function)?;
    let (arguments, errors) = custom_inputs(arguments, &interface.custom_inputs, resource);
    if !errors.is_empty() {
        return Err(to_error_class(errors));
    }
    opts.domain = domain;
    opts.refs = Some(refs);
    opts.args = Some(arguments);
    crate::calculate(resource, interface.calculation, opts)
}

/// Combines the options given to a function with the default options of its interface: loads are
/// added to each other, `page` and `bulk_options` are merged, and other given options win.
pub fn merge_default_opts(mut opts: Opts, mut defaults: Opts) -> Opts {
    opts.load = match (defaults.load.take(), opts.load.take()) {
        (Some(mut load), Some(given)) => {
            load.extend(given);
            Some(load)
        }
        (default, given) => given.or(default),
    };
    opts.bulk_options = match (defaults.bulk_options.take(), opts.bulk_options.take()) {
        (Some(default), Some(given)) => Some(Box::new(given.or(*default))),
        (default, given) => given.or(default),
    };
    opts.page = match (defaults.page.take(), opts.page.take()) {
        (Some(default), Some(given)) if !given.disabled && !default.disabled => Some(PageOpts {
            disabled: false,
            limit: given.limit.or(default.limit),
            offset: given.offset.or(default.offset),
            after: given.after.or(default.after),
            before: given.before.or(default.before),
            count: given.count.or(default.count),
            filter: given.filter.or(default.filter),
        }),
        (default, given) => given.or(default),
    };
    opts.or(defaults)
}

/// How the records of an update or destroy were given.
enum Method {
    Query,
    Many,
    Id(Value),
}
enum Target {
    Changeset(Box<Changeset>),
    Bulk(Method, BulkTarget),
}

/// A call with everything resolved that does not depend on the kind of action.
struct Call<'a> {
    config: &'a InterfaceConfig,
    action: &'static Arc<Action>,
    /// Expects a single record.
    get: bool,
    params: Map,
    /// The values of `get_by`.
    filter: Map,
    opts: Opts,
    /// The errors of custom inputs.
    errors: Vec<AshError>,
}
impl<'a> Call<'a> {
    fn prepare(
        config: &'a InterfaceConfig,
        mut args: Map,
        params: Map,
        opts: Opts,
    ) -> Result<Self> {
        let InterfaceConfig { resource, interface, .. } = config;
        let resource = *resource;
        let action = resource.action(interface.action).ok_or_else(|| {
            AshError::framework(format!(
                "The interface of {resource:?} refers to a non-existent action {}",
                interface.action
            ))
        })?;
        let mut filter = Map::new();
        for key in filter_keys(resource, interface, action)? {
            filter.put(key, args.remove_name(key).unwrap_or(Value::Nil));
        }
        for arg in &interface.args {
            if let InterfaceArg::Optional(name) = arg
                && !args.has_name(*name)
            {
                args.put(*name, default_value(resource, action, *name));
            }
        }
        let opts = match &interface.default_options {
            Some(defaults) => merge_default_opts(opts, defaults()),
            None => opts,
        };
        let get = interface.get
            || !interface.get_by.is_empty()
            || interface.get_by_identity.is_some()
            || action.get;
        let mut call =
            Call { config, action, get, params: Map::new(), filter, opts, errors: vec![] };
        (call.params, call.errors) = call.input(params.merge(args))?;
        Ok(call)
    }
    /// Checks and transforms the input of the function.
    fn input(&self, params: Map) -> Result<(Map, Vec<AshError>)> {
        let Interface { name, args, exclude_inputs, custom_inputs: customs, .. } =
            &self.config.interface;
        let resource = self.config.resource;
        let has_reference = self.config.interface.require_reference
            && !self.get
            && matches!(self.action.type_, ActionType::Update | ActionType::Destroy);
        let arity = args.len() + self.filter.len() + usize::from(has_reference) + 2;
        let function = format!("{resource:?}.{name}/{arity}");
        reject_excluded(&params, exclude_inputs, &function)?;
        Ok(custom_inputs(params, customs, resource))
    }
    /// Moves the options that apply to building a changeset, query or input out of the options.
    fn take_subject_opts(&mut self) -> Opts {
        let opts = &mut self.opts;
        Opts {
            domain: self.config.domain,
            actor: opts.actor.take(),
            tenant: opts.tenant.take(),
            as_of: opts.as_of.take(),
            scope: opts.scope.take(),
            authorize: opts.authorize.take(),
            tracer: std::mem::take(&mut opts.tracer),
            context: opts.context.take(),
            private_arguments: opts.private_arguments.take(),
            ..Opts::default()
        }
    }
    fn take_changeset_opts(&mut self) -> Opts {
        let mut opts = self.take_subject_opts();
        opts.skip_unknown_inputs = self.opts.skip_unknown_inputs.take();
        opts
    }
    fn expect_resource(&self, what: &str, resource: Resource) -> Result<()> {
        let expected = self.config.resource;
        if resource == expected {
            return Ok(());
        }
        Err(AshError::framework(format!(
            "{what} resource {resource:?} does not match expected resource {expected:?}."
        )))
    }

    // Reading
    fn read_query(&mut self) -> Result<Query> {
        let query = match self.opts.query.take() {
            Some(query) => *query,
            None => Query::new(self.config.resource),
        };
        self.expect_resource("Query", query.resource)?;
        let query = std::mem::take(&mut self.errors)
            .into_iter()
            .fold(query, |query, error| query.add_error(error));
        let query_opts = self.take_subject_opts();
        let params = std::mem::take(&mut self.params);
        Ok(apply_get_by_filter(
            query.for_read(self.action.name, params, query_opts),
            &std::mem::take(&mut self.filter),
        ))
    }
    fn read(mut self) -> Result<InterfaceResult> {
        let query = self.read_query()?;
        let not_found_error =
            self.opts.not_found_error.take().unwrap_or(self.config.interface.not_found_error);
        let stream = Opts::is_true(self.opts.stream.take());
        let stream_options = self.opts.stream_options.take();
        if self.get {
            return Ok(match crate::read_one(query, self.opts)? {
                Some(record) => InterfaceResult::Record(record),
                None if not_found_error => return Err(self.config.not_found(None)),
                None => InterfaceResult::None,
            });
        }
        if stream {
            let opts = stream_options.map(|opts| *opts).unwrap_or_default().or(self.opts);
            return crate::stream(query, opts).map(InterfaceResult::Stream);
        }
        crate::read(query, self.opts).map(InterfaceResult::Records)
    }

    // Generic actions
    fn action_input(&mut self) -> ActionInput {
        let opts = self.take_subject_opts();
        let params = std::mem::take(&mut self.params);
        let input = ActionInput::for_action(self.config.resource, self.action.name, params, opts);
        let errors = std::mem::take(&mut self.errors);
        errors.into_iter().fold(input, |input, error| input.add_error(error))
    }

    // Creates, updates and destroys
    fn create_changeset(&mut self) -> Result<Changeset> {
        let initial = match self.opts.changeset.take() {
            Some(changeset) => {
                self.expect_resource("Changeset", changeset.resource)?;
                Initial::Changeset(changeset)
            }
            None => Initial::Resource(self.config.resource),
        };
        let changeset = Changeset::new(initial).add_errors(std::mem::take(&mut self.errors));
        let opts = self.take_changeset_opts();
        let params = std::mem::take(&mut self.params);
        Ok(Changeset::for_create(changeset, self.action.name, params, opts))
    }
    /// The changeset to run, or the records for a bulk action.
    fn target(&mut self, reference: Reference) -> Result<Target> {
        let resource = self.config.resource;
        let initial = match reference {
            Reference::Changeset(changeset) => {
                self.expect_resource("Changeset", changeset.resource)?;
                Initial::Changeset(changeset)
            }
            Reference::Record(record) => {
                self.expect_resource("Record", record.resource)?;
                Initial::Record(record)
            }
            Reference::Query(query) => {
                self.expect_resource("Query", query.resource)?;
                return Ok(Target::Bulk(Method::Query, (*query).into()));
            }
            Reference::Many(items) => {
                let is_record = |item: &Value| matches!(item, Value::Record(_));
                let target = if items.iter().all(is_record) {
                    BulkTarget::Records(items.into_iter().filter_map(Value::into_record).collect())
                } else {
                    BulkTarget::Identifiers(items)
                };
                return Ok(Target::Bulk(Method::Many, target));
            }
            Reference::Id(id) => {
                let filter = crate::filter::get_filter(resource, &id)
                    .map_err(|error| to_error_class(vec![error]))?;
                let query = Query::new(resource).filter(filter).limit(1);
                return Ok(Target::Bulk(Method::Id(id), query.into()));
            }
            Reference::None => {
                let query = match self.opts.query.take() {
                    Some(query) => *query,
                    None => Query::new(resource),
                };
                self.expect_resource("Query", query.resource)?;
                let query = apply_get_by_filter(query, &std::mem::take(&mut self.filter));
                return Ok(Target::Bulk(Method::Query, query.into()));
            }
        };
        let mut changeset = Changeset::new(initial);
        match get_by_filter((&changeset).into(), &self.filter) {
            Ok(None) => {}
            Ok(Some(filter)) => changeset = changeset.filter(filter),
            Err(errors) => changeset = changeset.add_errors(errors),
        }
        let changeset = changeset.add_errors(std::mem::take(&mut self.errors));
        let opts = self.take_changeset_opts();
        let params = std::mem::take(&mut self.params);
        let name = self.action.name;
        Ok(Target::Changeset(Box::new(match self.action.type_ {
            ActionType::Destroy => Changeset::for_destroy(changeset, name, params, opts),
            _ => Changeset::for_update(changeset, name, params, opts),
        })))
    }
    fn run_changeset(
        mut self,
        changeset: Changeset,
    ) -> Result<(InterfaceResult, Vec<Notification>)> {
        self.opts.bulk_options = None;
        if self.action.type_ == ActionType::Destroy {
            let returns_record = Opts::is_true(self.opts.return_destroyed);
            let (record, notifications) =
                crate::destroy_returning_notifications(changeset, self.opts)?;
            let record = record.filter(|_| returns_record);
            let result = record.map_or(InterfaceResult::None, InterfaceResult::Record);
            return Ok((result, notifications));
        }
        let (record, notifications) = crate::update_returning_notifications(changeset, self.opts)?;
        Ok((InterfaceResult::Record(record), notifications))
    }
    fn run_bulk(
        mut self,
        method: Method,
        target: BulkTarget,
    ) -> Result<(InterfaceResult, Vec<Notification>)> {
        let resource = self.config.resource;
        let is_destroy = self.action.type_ == ActionType::Destroy;
        let id = match method {
            Method::Id(id) => Some(id),
            Method::Query | Method::Many => None,
        };
        let single = id.is_some() || self.get;
        if !self.errors.is_empty() {
            let errors = std::mem::take(&mut self.errors);
            if single {
                return Err(to_error_class(errors));
            }
            return Ok((InterfaceResult::Bulk(failed(errors)), vec![]));
        }
        if let BulkTarget::Query(query) = &target
            && let Some(error) = query.to_error()
        {
            return Err(error);
        }
        let changeset_opts = self.take_changeset_opts();
        let return_destroyed = Opts::is_true(self.opts.return_destroyed);
        let return_notifications = self.opts.return_notifications;
        let bulk_options = self.opts.bulk_options.take().map(|opts| *opts).unwrap_or_default();
        self.opts.return_destroyed = None;
        self.opts.atomic_upgrade = None;
        let mut opts = bulk_options.or(self.opts).or(changeset_opts);
        opts.resource = Some(resource);
        if single {
            let supports_errors = crate::data_layer::can(resource, Feature::ExprError);
            let authorize_with =
                if supports_errors { AuthorizeWith::Error } else { AuthorizeWith::Filter };
            opts.return_records = Some(true);
            opts.return_errors = Some(true);
            opts.authorize_with.get_or_insert(authorize_with);
            opts.notify = Some(true);
            opts.allow_stream_with = Some(StreamStrategy::FullRead);
        } else if is_destroy {
            opts.return_records = opts.return_records.or(Some(return_destroyed));
        }
        opts.strategy.get_or_insert_with(|| {
            vec![BulkStrategy::Atomic, BulkStrategy::Stream, BulkStrategy::AtomicBatches]
        });

        let (name, params) = (self.action.name, std::mem::take(&mut self.params));
        let query = match (&target, single) {
            (BulkTarget::Query(query), true) => Some(format!("{query:?}")),
            _ => None,
        };
        let mut result = if is_destroy {
            crate::bulk_destroy(target, name, params, opts)
        } else {
            crate::bulk_update(target, name, params, opts)
        };
        if !single {
            return Ok((InterfaceResult::Bulk(result), vec![]));
        }
        if result.status != BulkStatus::Success {
            return Err(to_error_class(result.errors.take().unwrap_or_default()));
        }
        let notifications = match return_notifications {
            Some(true) => result.notifications.take().unwrap_or_default(),
            _ => vec![],
        };
        let mut records = result.records.take().unwrap_or_default();
        if records.len() > 1 {
            let error = AshError::new(ErrorKind::MultipleResults).with("count", records.len());
            let error = query.into_iter().fold(error, |error, query| error.with("query", query));
            return Err(to_error_class(vec![error]));
        }
        let record = records.pop().ok_or_else(|| self.config.not_found(id))?;
        let result = if is_destroy && !return_destroyed {
            InterfaceResult::None
        } else {
            InterfaceResult::Record(record)
        };
        Ok((result, notifications))
    }
}
impl InterfaceConfig {
    fn not_found(&self, primary_key: Option<Value>) -> AshError {
        let mut error = AshError::new(ErrorKind::NotFound).resource(self.resource);
        if let Some(primary_key) = primary_key {
            error = error.with("primary_key", primary_key);
        }
        to_error_class(vec![error])
    }
}
fn failed(errors: Vec<AshError>) -> BulkResult {
    BulkResult {
        status: BulkStatus::Error,
        errors: Some(vec![to_error_class(errors)]),
        records: None,
        notifications: None,
        error_count: 1,
    }
}

/// The fields of `get_by`, or of the identity of `get_by_identity`.
fn filter_keys(resource: Resource, interface: &Interface, action: &Action) -> Result<Vec<Atom>> {
    if !matches!(action.type_, ActionType::Read | ActionType::Update | ActionType::Destroy) {
        return Ok(vec![]);
    }
    match interface.get_by_identity {
        Some(identity) => match resource.identity(identity) {
            Some(identity) => Ok(identity.keys.clone()),
            None => Err(AshError::new(ErrorKind::NoIdentityFound)
                .resource(resource)
                .with("identity", identity)),
        },
        None => Ok(interface.get_by.clone()),
    }
}
/// The value of an optional argument that was not given: the default of the argument or attribute.
fn default_value(resource: Resource, action: &Action, name: Atom) -> Value {
    let default = match action.argument(name) {
        Some(argument) => argument.default.as_ref(),
        None => resource.attribute(name).and_then(|attribute| {
            let update_default = attribute.update_default.as_ref();
            update_default.filter(|_| action.is_update_like()).or(attribute.default.as_ref())
        }),
    };
    default.map(|default| default.resolve()).unwrap_or(Value::Nil)
}
fn reject_excluded(params: &Map, excluded: &[Atom], function: &str) -> Result<()> {
    let given: Vec<&str> =
        excluded.iter().filter(|name| params.has_name(**name)).map(Atom::as_str).collect();
    if given.is_empty() {
        return Ok(());
    }
    let given = given.join(", ");
    Err(AshError::framework(format!("Input(s) `{given}` not accepted by {function}")))
}

/// Casts and transforms the inputs that only exist in the code interface.
fn custom_inputs(
    mut params: Map,
    inputs: &[CustomInput],
    resource: Resource,
) -> (Map, Vec<AshError>) {
    let mut errors = vec![];
    for CustomInput { argument, transform_to, transform_using } in inputs {
        let name = argument.name;
        let required = || AshError::required(name, "custom_input").resource(resource);
        let key =
            [Value::Atom(name), Value::str(name)].into_iter().find(|key| params.contains_key(key));
        let Some(key) = key else {
            if !argument.allow_nil {
                errors.push(required());
            }
            continue;
        };
        let value = params.get(&key).cloned().unwrap_or(Value::Nil);
        let value = crate::types::handle_indexed_maps(&argument.type_, value);
        let cast = crate::types::cast(&argument.type_, value.clone(), &argument.constraints);
        let cast = match cast {
            Ok(Value::Nil) if !argument.allow_nil => {
                errors.push(required());
                continue;
            }
            Ok(cast) => cast,
            Err(error) => {
                let kind = ErrorKind::InvalidCustomInput;
                errors.extend(crate::types::errors_for_field(error, name, kind, Some(&value)));
                continue;
            }
        };
        let transformed = match transform_using {
            Some(using) => using(cast),
            None => Ok(cast),
        };
        match transformed {
            Ok(value) => {
                let key = match transform_to {
                    Some(to) => {
                        params.remove(&key);
                        Value::Atom(*to)
                    }
                    None => key,
                };
                params.insert(key, value);
            }
            Err(error) => errors.push(error),
        }
    }
    (params, errors)
}

/// Filters a query by the fields of a map, casting the values like arguments. Used by `get_by`.
pub fn apply_get_by_filter(query: Query, fields: &Map) -> Query {
    match get_by_filter((&query).into(), fields) {
        Ok(None) => query,
        Ok(Some(filter)) => query.filter(filter),
        Err(errors) => errors.into_iter().fold(query, |query, error| query.add_error(error)),
    }
}
fn get_by_filter(
    subject: crate::SubjectRef<'_>,
    fields: &Map,
) -> std::result::Result<Option<Expr>, Vec<AshError>> {
    let resource = subject.resource();
    let kind = match subject {
        crate::SubjectRef::Query(_) => ErrorKind::InvalidQueryArgument,
        _ => ErrorKind::InvalidArgument,
    };
    let mut filter: Option<Expr> = None;
    for (key, value) in fields {
        let name = Atom::new(key.as_text().unwrap_or_default());
        let invalid = |message: &str| {
            vec![AshError::new(kind).field(name).message(message).value(value.clone())]
        };
        let (type_, constraints): (TypeRef, Keyword) = match resource.field(name) {
            Some(Field::Attribute(field)) => (field.type_.clone(), field.constraints.clone()),
            Some(Field::Calculation(field)) => (field.type_.clone(), field.constraints.clone()),
            Some(Field::Aggregate(field)) => {
                resource.aggregate_type(&field).map_err(|_| invalid(error_message("is invalid")))?
            }
            Some(Field::Relationship(_)) => {
                return Err(invalid("cannot get_by on a relationship"));
            }
            None => return Err(invalid(error_message("is invalid"))),
        };
        let constraints = crate::types::include_source(&type_, &constraints, subject);
        let input = crate::types::handle_indexed_maps(&type_, value.clone());
        let cast = crate::types::cast(&type_, input, &constraints)
            .map_err(|error| crate::types::errors_for_field(error, name, kind, Some(value)))?;
        if cast.is_nil() {
            return Err(invalid(error_message("is invalid")));
        }
        let equal = Expr::field(name).eq(cast);
        filter = Some(match filter {
            Some(filter) => filter.and(equal),
            None => equal,
        });
    }
    Ok(filter)
}
