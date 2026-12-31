//! What the steps for actions have in common.

use super::{
    Argument, Arguments, Context, ContextExt, DefaultDomain, Guard, IntoSteps, Outcome, Step,
    StepError, StepImpl, Template, collect,
};
use crate::data_layer;
use crate::error::ErrorKind;
use crate::resource::{Action, ActionType};
use crate::{AshError, Atom, Domain, LoadStatement, Map, Opts, Resource, Result, Value};
use ::reactor::{BoxError, Name, Part, TransformFn};
use std::sync::Arc;

/// Whether the effects of a step are reverted when the reactor fails.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Undo {
    #[default]
    Never,
    Always,
    /// Not inside of a transaction, which will be rolled back.
    OutsideTransaction,
}
impl Undo {
    pub(super) fn applies(self, resource: Resource) -> bool {
        match self {
            Undo::Never => false,
            Undo::Always => true,
            Undo::OutsideTransaction => !data_layer::in_transaction(resource),
        }
    }
}

/// A template, and optionally a function that changes its value.
#[derive(Clone)]
pub struct Source {
    template: Template,
    transform: Option<TransformFn<Value>>,
}
impl Source {
    /// Changes the value before it is used, after the changes so far.
    pub fn then<R: Into<Value>, E: Into<BoxError>>(
        self,
        f: impl Fn(Value) -> Result<R, E> + Send + Sync + 'static,
    ) -> Self {
        let first = self.transform;
        let transform: TransformFn<Value> = Arc::new(move |value| {
            let value = first.as_ref().map_or_else(|| Ok(value.clone()), |f| f(value.clone()))?;
            f(value).map(Into::into).map_err(|error| StepError::new(error))
        });
        Source { template: self.template, transform: Some(transform) }
    }
    pub(super) fn into_argument(self, name: impl Into<Name>) -> Argument<Value> {
        Argument { transform: self.transform, ..Argument::new(name, self.template) }
    }
}
impl From<Template> for Source {
    fn from(template: Template) -> Self {
        Source { template, transform: None }
    }
}
/// A constant.
impl From<Value> for Source {
    fn from(value: Value) -> Self {
        Source::from(Template::from(value))
    }
}
impl From<LoadStatement> for Source {
    fn from(load: LoadStatement) -> Self {
        Source::from(Value::opaque(load))
    }
}
/// The load statement in a value.
pub(super) fn load_statement(value: &Value) -> Result<LoadStatement> {
    match value {
        Value::Opaque(opaque) if opaque.downcast_ref::<LoadStatement>().is_some() => {
            Ok(opaque.downcast_ref::<LoadStatement>().cloned().unwrap_or_default())
        }
        value => LoadStatement::from_value(value),
    }
}
/// Additions to [`Template`].
pub trait TemplateExt {
    /// Changes the value before it is used: `result("user").map(|user| Ok(user.field("id")))`.
    fn map<R: Into<Value>, E: Into<BoxError>>(
        self,
        f: impl Fn(Value) -> Result<R, E> + Send + Sync + 'static,
    ) -> Source;
}
impl TemplateExt for Template {
    fn map<R: Into<Value>, E: Into<BoxError>>(
        self,
        f: impl Fn(Value) -> Result<R, E> + Send + Sync + 'static,
    ) -> Source {
        Source::from(self).then(f)
    }
}

type TransformInputs = Arc<dyn Fn(Map) -> Result<Map, StepError> + Send + Sync>;
/// Inputs that were added together.
#[derive(Clone, Default)]
struct Inputs {
    sources: Vec<(Atom, Source)>,
    transform: Option<TransformInputs>,
}
impl Inputs {
    fn names(&self) -> impl Iterator<Item = &Atom> {
        self.sources.iter().map(|(name, _)| name)
    }
}
/// A step whose result is a map of the sources. Its name is `{:kind, :step, [:names]}`.
pub(super) fn collect_sources(
    kind: &str,
    step: &Name,
    sources: Vec<(Atom, Source)>,
) -> Step<Value> {
    let mut names: Vec<Name> = sources.iter().map(|(name, _)| name.as_str().into()).collect();
    names.sort();
    let name = Name::composite([Part::from(kind), step.into(), Part::List(names)]);
    collect_as(name, sources)
}
pub(super) fn collect_as(name: Name, sources: Vec<(Atom, Source)>) -> Step<Value> {
    let mut step = collect(name);
    step.max_retries = None;
    step.arguments =
        sources.into_iter().map(|(name, source)| source.into_argument(name.as_str())).collect();
    step
}

/// What a step for an action does.
pub trait Kind: Send + Sync + Sized + 'static {
    #[doc(hidden)]
    const NAME: &'static str;
    /// The name of the kind of step, for diagrams.
    #[doc(hidden)]
    const STEP: &'static str;
    #[doc(hidden)]
    const TYPE: ActionType;
    /// Checks the options.
    #[doc(hidden)]
    fn check(&self, _step: &Shared) -> Result<(), String> {
        Ok(())
    }
    #[doc(hidden)]
    fn run(&self, call: &Call<'_>) -> Result<Outcome<Value>>;
    /// Steps that prepare arguments of the step. The arguments are added to it.
    #[doc(hidden)]
    fn prepare(&mut self, _step: &mut Step<Value>) -> Vec<Step<Value>> {
        vec![]
    }
}
/// The options of all steps for actions.
#[doc(hidden)]
#[derive(Clone)]
pub struct Shared {
    pub(super) name: Name,
    pub(super) resource: Resource,
    pub(super) action: Atom,
    pub(super) domain: Option<Domain>,
    pub(super) authorize: Option<bool>,
    pub(super) undo: Undo,
    pub(super) undo_action: Option<Atom>,
}

/// A step that runs an action.
///
/// The type parameter says which kind of action, and has options of its own.
pub struct ActionStep<K> {
    pub(super) step: Step<Value>,
    pub(super) kind: K,
    resource: Resource,
    action: Option<Atom>,
    domain: Option<Domain>,
    authorize: Option<bool>,
    undo: Undo,
    undo_action: Option<Atom>,
    inputs: Vec<Inputs>,
}

impl<K: Kind> ActionStep<K> {
    pub(super) fn new(name: impl Into<Name>, resource: impl Into<Resource>, kind: K) -> Self {
        ActionStep {
            step: unfinished(name),
            kind,
            resource: resource.into(),
            action: None,
            domain: None,
            authorize: None,
            undo: Undo::Never,
            undo_action: None,
            inputs: vec![],
        }
    }
    /// Sets options of the step itself, for example with [`Step::when`].
    pub fn configure(mut self, f: impl FnOnce(Step<Value>) -> Step<Value>) -> Self {
        self.step = f(self.step);
        self
    }
    /// Runs the step after another one, without using its result.
    pub fn wait_for(self, step: impl Into<Name>) -> Self {
        self.configure(|own| own.wait_for(step))
    }
    pub(super) fn argument(self, name: &str, source: impl Into<Source>) -> Self {
        let argument = source.into().into_argument(name);
        self.configure(|step| step.with_argument(argument))
    }
    /// Decides whether the action runs, and what the result is otherwise. The function gets what the
    /// step was given: `input` with the whole input of the action, `initial`, `actor`, and so on.
    pub fn guard(
        self,
        guard: impl Fn(&Arguments<Value>, &Context) -> Guard<Value> + Send + Sync + 'static,
    ) -> Self {
        self.configure(|step| step.guard(guard))
    }
    /// Only runs the action when the predicate is true. The result is `nil` otherwise. See
    /// [`ActionStep::guard`].
    pub fn where_(
        self,
        predicate: impl Fn(&Arguments<Value>, &Context) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.guard(move |arguments, context| match predicate(arguments, context) {
            true => Guard::Continue,
            false => Guard::Skip(Ok(Value::Nil)),
        })
    }
    /// The action to run. Defaults to the primary action.
    pub fn action(mut self, action: impl Into<Atom>) -> Self {
        self.action = Some(action.into());
        self
    }
    /// Defaults to the domain of the resource.
    pub fn domain(mut self, domain: Domain) -> Self {
        self.domain = Some(domain);
        self
    }
    /// Whether to run authorizers.
    pub fn authorize(mut self, authorize: bool) -> Self {
        self.authorize = Some(authorize);
        self
    }
    /// Who performs the action, in place of the actor of the reactor.
    pub fn actor(self, actor: impl Into<Source>) -> Self {
        self.argument("actor", actor)
    }
    pub fn tenant(self, tenant: impl Into<Source>) -> Self {
        self.argument("tenant", tenant)
    }
    /// A map to use as the context of the action.
    pub fn context(self, context: impl Into<Source>) -> Self {
        self.argument("context", context)
    }
}
impl<K: Kind + TakesInput> ActionStep<K> {
    /// Only runs the action when the predicate is true for its input. The result is `nil`
    /// otherwise.
    pub fn when(self, predicate: impl Fn(&Map, &Context) -> bool + Send + Sync + 'static) -> Self {
        self.where_(move |arguments, context| {
            arguments
                .get("input")
                .and_then(Value::as_map)
                .is_some_and(|input| predicate(input, context))
        })
    }
    /// Adds an input of the action.
    pub fn input(mut self, name: impl Into<Atom>, source: impl Into<Source>) -> Self {
        if self.inputs.last().is_none_or(|block| block.transform.is_some()) {
            self.inputs.push(Inputs::default());
        }
        if let Some(block) = self.inputs.last_mut() {
            block.sources.push((name.into(), source.into()));
        }
        self
    }
    /// Adds several inputs of the action. Each call collects them in a step of its own.
    pub fn inputs(
        mut self,
        inputs: impl IntoIterator<Item = (impl Into<Atom>, impl Into<Source>)>,
    ) -> Self {
        let sources = inputs.into_iter().map(|(name, source)| (name.into(), source.into()));
        self.inputs.push(Inputs { sources: sources.collect(), transform: None });
        self
    }
    /// Adds inputs that are changed together before they are given to the action, in a step of its
    /// own. Inputs that are added later win.
    pub fn inputs_with<E: Into<BoxError>>(
        mut self,
        inputs: impl IntoIterator<Item = (impl Into<Atom>, impl Into<Source>)>,
        transform: impl Fn(Map) -> Result<Map, E> + Send + Sync + 'static,
    ) -> Self {
        let sources = inputs.into_iter().map(|(name, source)| (name.into(), source.into()));
        self.inputs.push(Inputs {
            sources: sources.collect(),
            transform: Some(Arc::new(move |map| {
                transform(map).map_err(|error| StepError::new(error))
            })),
        });
        self
    }
}
impl<K: Kind + Undoable> ActionStep<K> {
    /// Whether, and with which action, the step is undone when the reactor fails.
    pub fn undo(mut self, undo: Undo, action: impl Into<Atom>) -> Self {
        self.undo = undo;
        self.undo_action = Some(action.into());
        self
    }
}
impl<K: Kind + Loads> ActionStep<K> {
    /// What to load on the result: a [`LoadStatement`], or a template for a value with names.
    pub fn load(self, load: impl Into<Source>) -> Self {
        self.argument("load", load)
    }
}
/// Kinds of steps that have inputs.
#[doc(hidden)]
pub trait TakesInput {}
/// Kinds of steps that can be undone.
#[doc(hidden)]
pub trait Undoable {}
/// Kinds of steps that can load something on their result.
#[doc(hidden)]
pub trait Loads {}

struct Unfinished;
impl StepImpl<Value> for Unfinished {
    fn run(&self, _: &Arguments<Value>, _: &Context) -> Result<Outcome<Value>, StepError> {
        Err("the step has no implementation".into())
    }
}
/// A step without an implementation, to add options to.
pub(super) fn unfinished(name: impl Into<Name>) -> Step<Value> {
    Step::with_impl(name, Unfinished)
}

/// An invalid definition of a step.
pub(super) fn invalid(message: impl Into<String>) -> StepError {
    AshError::new(ErrorKind::InvalidDsl).message(message).into()
}
fn sentence(words: impl IntoIterator<Item = Atom>, last_separator: &str) -> String {
    let mut words: Vec<String> = words.into_iter().map(|word| format!("`{word}`")).collect();
    match words.pop() {
        Some(last) if !words.is_empty() => {
            format!("{}{last_separator}{last}", words.join(", "))
        }
        last => last.unwrap_or_default(),
    }
}
fn did_you_mean(names: Vec<Atom>) -> String {
    if names.is_empty() {
        return String::new();
    }
    format!("\n\nDid you mean {}?", sentence(names, " or "))
}

impl<K: Kind> ActionStep<K> {
    fn resolve_action(&self) -> Result<&'static Arc<Action>, StepError> {
        let (kind, name, resource) = (K::NAME, &self.step.name, self.resource);
        let of_type = || resource.actions().iter().filter(|a| a.type_ == K::TYPE).map(|a| a.name);
        match self.action {
            Some(action) => resource.action_of_type(action, K::TYPE).ok_or_else(|| {
                invalid(format!(
                    "The {kind} step `:{name}` refers to an action named `{action}` which doesn't \
                     exist.{}",
                    did_you_mean(of_type().collect())
                ))
            }),
            None => resource.primary_action(K::TYPE).ok_or_else(|| {
                let names: Vec<Atom> = of_type().collect();
                let available = match names.is_empty() {
                    true => String::new(),
                    false => {
                        format!("\n\nAvailable {kind} actions are {}.", sentence(names, " and "))
                    }
                };
                invalid(format!(
                    "The step `:{name}` has no action name specified and no primary {kind} \
                     action.{available}"
                ))
            }),
        }
    }
    fn check_inputs(&self, action: &Action) -> Result<(), StepError> {
        let (kind, name) = (K::NAME, &self.step.name);
        let blocks: Vec<Vec<Atom>> =
            self.inputs.iter().map(|block| block.names().copied().collect()).collect();
        let in_all = |name: &Atom| blocks.iter().all(|names| names.contains(name));
        let mut duplicates: Vec<Atom> = vec![];
        for names in &blocks {
            for (index, name) in names.iter().enumerate() {
                let is_repeated = names[..index].contains(name);
                let is_everywhere = blocks.len() > 1 && in_all(name);
                if (is_repeated || is_everywhere) && !duplicates.contains(name) {
                    duplicates.push(*name);
                }
            }
        }
        if !duplicates.is_empty() {
            let what = match duplicates.as_slice() {
                [key] => format!("`{key}`"),
                _ => format!("the keys {}", sentence(duplicates, " and ")),
            };
            return Err(invalid(format!(
                "The {kind} step `:{name}` defines multiple inputs for {what}.\n"
            )));
        }
        if blocks.iter().any(Vec::is_empty) {
            return Err(invalid(format!(
                "The {kind} step `:{name}` defines an empty input template.\n"
            )));
        }
        let mut allowed = self.resource.attribute_names();
        allowed.extend(action.arguments.iter().map(|argument| argument.name));
        let plain = self.inputs.iter().filter(|block| block.transform.is_none());
        let mut unknown: Vec<Atom> = plain.flat_map(|block| block.names().copied()).collect();
        unknown.retain(|name| !allowed.contains(name));
        let what = match unknown.as_slice() {
            [] => return Ok(()),
            [extra] => format!("an input named `{extra}` which doesn't exist"),
            _ => {
                let names = sentence(unknown, " and ");
                format!("inputs named {names} which don't exist")
            }
        };
        Err(invalid(format!(
            "The {kind} step `:{name}` refers to {what}.{}\n",
            did_you_mean(allowed)
        )))
    }
}
/// Merges the results of several steps with inputs. The first argument is the one that wins.
struct MergeInputs;
impl StepImpl<Value> for MergeInputs {
    fn run(&self, arguments: &Arguments<Value>, _: &Context) -> Result<Outcome<Value>, StepError> {
        let mut merged = Map::new();
        for (_, inputs) in arguments.iter() {
            merged = <Map as crate::FromValue>::from_value(inputs.clone())?.merge(merged);
        }
        Ok(Outcome::done(merged))
    }
    fn describe(&self) -> String {
        "Ash.Reactor.MergeInputsStep".into()
    }
}
/// The steps that make the input of an action, and add it to the arguments of a step.
fn input_steps(step: &mut Step<Value>, inputs: Vec<Inputs>) -> Vec<Step<Value>> {
    let mut steps: Vec<Step<Value>> = vec![];
    for Inputs { sources, transform } in inputs {
        let mut collected = collect_sources("__input__", &step.name, sources);
        if let Some(transform) = transform {
            collected = collected.transform(move |arguments| {
                let inputs: Map = arguments
                    .into_iter()
                    .map(|(name, value)| (Atom::new(name.as_str()), value))
                    .collect();
                Ok::<_, StepError>(super::arguments_from(transform(inputs)?))
            });
        }
        steps.push(collected);
    }
    let result = |name: &Name| super::result(name);
    let input = match steps.as_slice() {
        [] => Template::from(Value::from(Map::new())),
        [only] => result(&only.name),
        several => {
            let names: Vec<Name> = several.iter().rev().map(|step| step.name.clone()).collect();
            let parts = ["__input__", step.name.as_str(), "__merge__"].map(Part::from);
            let parts = parts.into_iter().chain([Part::List(names.clone())]);
            let name = Name::composite(parts.collect::<Vec<_>>());
            let mut merge = Step::with_impl(name.clone(), MergeInputs);
            for (index, name) in names.iter().enumerate() {
                merge = merge.argument(format!("input_{index}"), result(name));
            }
            steps.push(merge);
            result(&name)
        }
    };
    step.arguments.push(Argument::new("input", input));
    steps
}
impl<K: Kind> IntoSteps<Value> for ActionStep<K> {
    fn into_steps(mut self) -> Result<Vec<Step<Value>>, StepError> {
        let action = self.resolve_action()?;
        self.check_inputs(action)?;
        let shared = Shared {
            name: self.step.name.clone(),
            resource: self.resource,
            action: action.name,
            domain: self.domain,
            authorize: self.authorize,
            undo: self.undo,
            undo_action: self.undo_action,
        };
        self.kind.check(&shared).map_err(invalid)?;
        let mut step = self.step;
        let mut steps = input_steps(&mut step, self.inputs);
        steps.extend(self.kind.prepare(&mut step));
        step.implementation = Arc::new(ActionImpl { shared, kind: self.kind });
        steps.push(step);
        Ok(steps)
    }
}

struct ActionImpl<K> {
    shared: Shared,
    kind: K,
}
/// The resources and actions that a step uses, for tools that show reactors.
#[derive(Clone, Debug, Default)]
pub struct StepUses {
    pub resources: Vec<Resource>,
    /// An action of the only resource.
    pub action: Option<Atom>,
    /// The action that undoes the step.
    pub undo_action: Option<Atom>,
}
impl StepUses {
    /// Nothing for steps that are not about resources, or that Ash knows nothing about.
    pub fn of(step: &Step<Value>) -> StepUses {
        let implementation = step.implementation.as_any();
        if let Some(shared) = implementation.and_then(|any| any.downcast_ref::<Shared>()) {
            return StepUses {
                resources: vec![shared.resource],
                action: Some(shared.action),
                undo_action: shared.undo_action.filter(|_| shared.undo != Undo::Never),
            };
        }
        let resources = implementation.and_then(|any| any.downcast_ref::<Vec<Resource>>());
        StepUses { resources: resources.cloned().unwrap_or_default(), ..Default::default() }
    }
}
impl<K: Kind> StepImpl<Value> for ActionImpl<K> {
    fn run(
        &self,
        arguments: &Arguments<Value>,
        context: &Context,
    ) -> Result<Outcome<Value>, StepError> {
        let call = Call { shared: &self.shared, arguments, context };
        Ok(self.kind.run(&call)?)
    }
    /// Steps stay in the thread of a transaction.
    fn is_async(&self, step: &Step<Value>) -> bool {
        step.async_ && !data_layer::in_transaction(self.shared.resource)
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(&self.shared)
    }
    fn describe(&self) -> String {
        K::STEP.into()
    }
}

/// A run of a step.
#[doc(hidden)]
pub struct Call<'a> {
    pub(super) shared: &'a Shared,
    pub(super) arguments: &'a Arguments<Value>,
    pub(super) context: &'a Context,
}
impl Call<'_> {
    /// An argument, unless it is `nil`.
    pub(super) fn given(&self, name: &str) -> Option<Value> {
        self.arguments.get(name).cloned().and_then(Value::into_option)
    }
    pub(super) fn domain(&self) -> Result<Domain> {
        let Shared { name, resource, domain, .. } = self.shared;
        let default = || self.context.data::<DefaultDomain>().map(|default| default.0);
        domain.or_else(|| resource.domain()).or_else(default).ok_or_else(|| {
            AshError::framework(format!(
                "The step `:{name}` has no domain. Set one on the step, on the resource, or as \
                 the default domain of the reactor."
            ))
        })
    }
    /// The options for building a changeset, query or action input.
    pub(super) fn subject_opts(&self) -> Result<Opts> {
        let domain = Some(self.domain()?);
        Ok(opts_for_step(self.arguments, self.context, domain, self.shared.authorize))
    }
    /// The options for running the changeset, query or action input.
    pub(super) fn action_opts(&self) -> Result<Opts> {
        let mut opts = Opts::new().domain(self.domain()?);
        opts.authorize = self.shared.authorize;
        if let Some(load) = self.given("load") {
            opts.load = Some(load_statement(&load)?);
        }
        opts.context = self.action_context()?;
        Ok(opts)
    }
    pub(super) fn action_context(&self) -> Result<Option<Map>> {
        self.given("context").map(<Map as crate::FromValue>::from_value).transpose()
    }
    /// The input for the action.
    pub(super) fn input(&self) -> Result<Map> {
        crate::FromValue::from_value(self.arguments.value("input"))
    }
    /// Reverts the step with `undo` when that is wanted.
    pub(super) fn undoable(
        &self,
        outcome: Outcome<Value>,
        undo: impl Fn(&Call<'_>, Atom) -> Result<()> + Send + Sync + 'static,
    ) -> Outcome<Value> {
        let Some(action) = self.shared.undo_action else { return outcome };
        if !self.shared.undo.applies(self.shared.resource) {
            return outcome;
        }
        let (shared, arguments) = (self.shared.clone(), self.arguments.clone());
        outcome.with_undo(move |context: &Context| {
            let resource = shared.resource;
            let writes = resource.action(action).is_none_or(|a| a.type_ != ActionType::Action);
            // Once the transaction is rolled back, nothing is left to undo, and nothing can be written.
            if writes && crate::process::rollback_error(resource).is_some() {
                return Ok(());
            }
            undo(&Call { shared: &shared, arguments: &arguments, context }, action)
        })
    }
}
/// The actor, tenant and so on for a step: its own ones, or the ones of the reactor.
pub(super) fn opts_for_step(
    arguments: &Arguments<Value>,
    context: &Context,
    domain: Option<Domain>,
    authorize: Option<bool>,
) -> Opts {
    let given = |name: &str| arguments.get(name).cloned().and_then(Value::into_option);
    let context = context.ash();
    let mut opts = Opts::new();
    opts.domain = domain;
    opts.actor = given("actor").or(context.actor);
    opts.tenant = given("tenant").or(context.tenant);
    opts.authorize = authorize.or(context.authorize);
    opts.tracer = context.tracer;
    opts
}
