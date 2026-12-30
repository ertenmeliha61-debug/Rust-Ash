//! The step that applies a change to a changeset.

use super::step::{Source, collect_sources, unfinished};
use super::{Arguments, Context, ContextExt, IntoSteps, Outcome, Step, StepError, StepImpl};
use crate::resource::change::{Change, IntoChange};
use crate::resource::validation::{IntoValidation, Validation};
use crate::{AshError, Atom, Changeset, FromValue, Map, Result, SubjectRef, Value};
use ::reactor::Name;
use indexmap::IndexMap;
use std::sync::Arc;

/// See [`change`].
pub struct ChangeStep {
    step: Step<Value>,
    options: Options,
    arguments: Vec<(Atom, Source)>,
}
#[derive(Clone)]
struct Options {
    change: Arc<dyn Change>,
    where_: Vec<Arc<dyn Validation>>,
    only_when_valid: bool,
    fail_if_invalid: bool,
}
/// Applies a change to a changeset, or to a new changeset for a resource. The result is the
/// changeset, for example for the `initial` option of a [`create`](super::create) step.
///
/// The arguments of the step are available as arguments of the changeset while the change runs.
pub fn change(
    name: impl Into<Name>,
    initial: impl Into<Source>,
    change: impl IntoChange,
) -> ChangeStep {
    ChangeStep {
        step: unfinished(name).with_argument(initial.into().into_argument("initial")),
        options: Options {
            change: change.into_change(),
            where_: vec![],
            only_when_valid: false,
            fail_if_invalid: false,
        },
        arguments: vec![],
    }
}
impl ChangeStep {
    /// Sets options of the step itself, for example with [`Step::when`].
    pub fn configure(mut self, f: impl FnOnce(Step<Value>) -> Step<Value>) -> Self {
        self.step = f(self.step);
        self
    }
    /// Runs the step after another one, without using its result.
    pub fn wait_for(self, step: impl Into<Name>) -> Self {
        self.configure(|own| own.wait_for(step))
    }
    /// Adds an argument for the change.
    pub fn argument(mut self, name: impl Into<Atom>, source: impl Into<Source>) -> Self {
        self.arguments.push((name.into(), source.into()));
        self
    }
    /// Only applies the change when a validation passes.
    pub fn where_(mut self, validation: impl IntoValidation) -> Self {
        self.options.where_.push(validation.into_validation());
        self
    }
    /// Skips the change when the changeset is invalid.
    pub fn only_when_valid(mut self, only_when_valid: bool) -> Self {
        self.options.only_when_valid = only_when_valid;
        self
    }
    /// Fails when the changeset is invalid afterwards.
    pub fn fail_if_invalid(mut self, fail_if_invalid: bool) -> Self {
        self.options.fail_if_invalid = fail_if_invalid;
        self
    }
}
impl StepImpl<Value> for Options {
    fn run(
        &self,
        arguments: &Arguments<Value>,
        context: &Context,
    ) -> Result<Outcome<Value>, StepError> {
        let mut changeset = match arguments.value("initial") {
            Value::Resource(resource) => Changeset::new(resource),
            Value::Record(record) => Changeset::new(Arc::unwrap_or_clone(record)),
            Value::Opaque(opaque) if opaque.downcast_ref::<Changeset>().is_some() => {
                opaque.downcast_ref::<Changeset>().cloned().expect("it was checked before")
            }
            other => {
                return Err(format!("expected a resource or changeset, got: {other:?}").into());
            }
        };
        let original: IndexMap<Atom, Value> = changeset.arguments.clone();
        let given: Vec<(Atom, Value)> = Map::from_value(arguments.value("arguments"))?
            .into_iter()
            .filter_map(|(name, value)| Some((Atom::new(name.as_text()?), value)))
            .collect();
        for (name, value) in &given {
            changeset.arguments.insert(*name, value.clone());
        }
        let mut changeset = self.apply(changeset, &context.ash());
        for (name, _) in &given {
            match original.get(name) {
                Some(value) => changeset.arguments.insert(*name, value.clone()),
                None => changeset.arguments.shift_remove(name),
            };
        }
        if self.fail_if_invalid && !changeset.valid {
            let error = changeset.to_error();
            return Err(error.unwrap_or_else(|| AshError::unknown("invalid changeset")).into());
        }
        Ok(Outcome::done(changeset))
    }
    fn describe(&self) -> String {
        "Ash.Reactor.ChangeStep".into()
    }
}
impl Options {
    fn apply(&self, changeset: Changeset, reactor: &crate::Context) -> Changeset {
        let context = crate::Context {
            source_context: changeset.context.clone(),
            tenant: changeset.tenant.clone().or_else(|| reactor.tenant.clone()),
            domain: changeset.domain.or(reactor.domain),
            ..reactor.clone()
        };
        let subject = SubjectRef::Changeset(&changeset);
        let applies = (changeset.valid || !self.only_when_valid)
            && self.where_.iter().all(|v| v.validate(subject, &context).is_ok());
        if applies { self.change.change(changeset, &context) } else { changeset }
    }
}
impl IntoSteps<Value> for ChangeStep {
    fn into_steps(self) -> Result<Vec<Step<Value>>, StepError> {
        let ChangeStep { mut step, options, arguments } = self;
        options.change.init().map_err(StepError::from)?;
        let arguments = collect_sources("__arguments__", &step.name, arguments);
        let arguments = arguments.run_async(step.async_);
        step = step.argument("arguments", super::result(&arguments.name));
        step.implementation = Arc::new(options);
        Ok(vec![arguments, step])
    }
}
