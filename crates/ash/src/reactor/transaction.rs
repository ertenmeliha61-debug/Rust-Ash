//! The step that runs other steps in a transaction.

use super::step::{invalid, unfinished};
use super::{Arguments, Context, IntoSteps, Nested, Options, Outcome, Step, StepError, StepImpl};
use crate::data_layer::{Feature, TransactionReason};
use crate::{AshError, Atom, Resource, Result, Value};
use ::reactor::{Completion, Failure, Name, ReactorError};
use std::sync::Arc;

/// See [`transaction`].
pub struct Transaction {
    step: Step<Value>,
    nested: Nested,
    resources: Vec<Resource>,
    timeout: Option<u64>,
}
/// Runs steps in a transaction of the given resources, one after the other. The transaction is
/// rolled back when one of them fails, and so is a transaction that the reactor runs in. The result
/// is the result of the last step, or of the one chosen with [`Transaction::returns`].
///
/// Steps inside of the transaction are not undone when a step after it fails.
pub fn transaction(
    name: impl Into<Name>,
    resources: impl IntoIterator<Item = impl Into<Resource>>,
) -> Transaction {
    Transaction {
        step: unfinished(name),
        nested: Nested::new(),
        resources: resources.into_iter().map(Into::into).collect(),
        timeout: Some(15_000),
    }
}
impl Transaction {
    /// Sets options of the step itself, for example with [`Step::when`].
    pub fn configure(mut self, f: impl FnOnce(Step<Value>) -> Step<Value>) -> Self {
        self.step = f(self.step);
        self
    }
    /// Runs the step after another one, without using its result.
    pub fn wait_for(self, step: impl Into<Name>) -> Self {
        self.configure(|own| own.wait_for(step))
    }
    /// Adds a step to the transaction.
    pub fn step(mut self, step: impl IntoSteps<Value>) -> Self {
        self.nested = self.nested.step(step);
        self
    }
    /// The step whose result is the result of the transaction. Defaults to the last one.
    pub fn returns(mut self, step: impl Into<Name>) -> Self {
        self.nested = self.nested.returns(step);
        self
    }
    /// How long the transaction may take, in milliseconds. 15 seconds by default; `None` for no
    /// limit.
    pub fn timeout(mut self, timeout: Option<u64>) -> Self {
        self.timeout = timeout;
        self
    }
}
struct TransactionImpl {
    nested: Nested,
    resources: Vec<Resource>,
    timeout: Option<u64>,
}
impl StepImpl<Value> for TransactionImpl {
    fn run(
        &self,
        arguments: &Arguments<Value>,
        context: &Context,
    ) -> Result<Outcome<Value>, StepError> {
        let name = context.current_step.clone().unwrap_or_else(|| "transaction".into());
        let reason = TransactionReason {
            type_: Atom::new("reactor_transaction"),
            ..TransactionReason::custom()
        };
        let run = || {
            let mut execution = self.nested.start(&name, arguments, context)?;
            match execution.run(&Options::sync())? {
                Completion::Complete(value) => Ok(value),
                Completion::Halted => Err(ReactorError::from(Failure::Halted).into()),
            }
        };
        // Also rolls back a surrounding transaction, or a part of the steps would be committed.
        let result: Result<Value, AshError> = crate::data_layer::transaction_with(
            &self.resources,
            self.timeout,
            &reason,
            Some(true),
            run,
        );
        Ok(Outcome::done(result?))
    }
    fn is_async(&self, _step: &Step<Value>) -> bool {
        false
    }
    fn nested_steps(&self) -> Vec<Arc<Step<Value>>> {
        self.nested.steps().to_vec()
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(&self.resources)
    }
    fn describe(&self) -> String {
        "Ash.Reactor.TransactionStep".into()
    }
}
impl IntoSteps<Value> for Transaction {
    fn into_steps(self) -> Result<Vec<Step<Value>>, StepError> {
        let Transaction { step, nested, resources, timeout } = self;
        let unsupported: Vec<String> = resources
            .iter()
            .filter(|resource| !crate::data_layer::can(**resource, Feature::Transact))
            .map(|resource| format!("`{resource:?}`"))
            .collect();
        match unsupported.as_slice() {
            [] => {}
            [resource] => {
                return Err(invalid(format!(
                    "The {resource} resource does not support transactions."
                )));
            }
            resources => {
                return Err(invalid(format!(
                    "The following resources do not support transactions: {}.",
                    resources.join(", ")
                )));
            }
        }
        nested.check(&step.name)?;
        let mut step = step.max_retries(0);
        step.implementation = Arc::new(TransactionImpl { nested, resources, timeout });
        Ok(vec![step])
    }
}
