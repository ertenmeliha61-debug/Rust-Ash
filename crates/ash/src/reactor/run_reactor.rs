//! Generic actions that run a reactor (`Ash.Resource.Actions.RunReactor`).

use super::{Options, Reactor, ReactorRef, arguments_from, context_from};
use crate::resource::action_impl::{ActionImpl, ActionResult, IntoActionImpl};
use crate::{ActionInput, Atom, Context, Map, Result, Value};
use std::sync::Arc;

/// Implements a generic action by running a reactor with the arguments of the action as inputs.
/// Every input of the reactor needs an argument or a default. A reactor can also be used directly as
/// the implementation of an action. In [`resource!`](crate::resource!) that is
/// `run reactor(MyReactor)` or `run MyReactor`.
///
/// The steps run with the actor, tenant and so on of the action. When the action has
/// `transaction? true`, they run one after the other in the thread of the transaction.
#[derive(Clone)]
pub struct RunReactor {
    pub reactor: ReactorRef,
    pub options: Options,
}
/// An implementation for a generic action. See [`RunReactor`].
pub fn run_reactor(reactor: impl Into<ReactorRef>) -> RunReactor {
    RunReactor { reactor: reactor.into(), options: Options::new() }
}
impl RunReactor {
    pub fn options(mut self, options: Options) -> Self {
        self.options = options;
        self
    }
}
impl ActionImpl for RunReactor {
    fn name(&self) -> Atom {
        Atom::new("Ash.Resource.Actions.RunReactor")
    }
    fn required_inputs(&self) -> Vec<Atom> {
        let Ok(reactor) = self.reactor.get() else { return vec![] };
        let required = reactor.inputs().iter().filter(|input| input.default.is_none());
        required.map(|input| Atom::new(input.name.as_str())).collect()
    }
    fn verify(&self) -> Result<()> {
        self.reactor.get().map(drop)
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn run(&self, input: &ActionInput, context: &Context) -> Result<ActionResult> {
        let reactor = self.reactor.get()?;
        let action = input.action.as_ref();
        let mut options = super::options_here(&self.options);
        if action.is_some_and(|action| action.transaction == Some(true)) {
            options.max_concurrency = Some(0);
        }
        let mut inputs = Map::from(&input.arguments);
        for input in reactor.inputs() {
            if input.default.is_none() && !inputs.has_name(input.name.as_str()) {
                inputs.put(input.name.as_str(), Value::Nil);
            }
        }
        let value =
            reactor.run(arguments_from(inputs), context_from(context.to_opts()), &options)?;
        let returns = action.is_some_and(|action| action.returns.is_some());
        Ok(if returns { value } else { Value::Nil }.into())
    }
}
impl IntoActionImpl for Reactor {
    fn into_action_impl(self) -> Arc<dyn ActionImpl> {
        Arc::new(run_reactor(self))
    }
}
impl IntoActionImpl for &Reactor {
    fn into_action_impl(self) -> Arc<dyn ActionImpl> {
        Arc::new(run_reactor(self))
    }
}
