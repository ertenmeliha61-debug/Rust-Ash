//! Steps that contain other steps or reactors, and small helpers.

mod around;
mod compose;
mod group;
mod helpers;
mod map;
mod recurse;
mod switch;

pub use around::{Around, RunSteps, RunTheseSteps};
pub use compose::Compose;
pub use group::Group;
pub use helpers::{Flunk, TextTemplate, collect, debug, flunk, template};
pub use map::Map;
pub use recurse::Recurse;
pub use switch::Switch;

use crate::{Arguments, Context, Name, Outcome, Step, StepError, StepImpl, Value};
use helpers::ReturnArgument;

/// Stands in for the implementation of a step that is still being built.
struct Unfinished;
impl<V: Value> StepImpl<V> for Unfinished {
    fn run(&self, _: &Arguments<V>, _: &Context<V>) -> Result<Outcome<V>, StepError> {
        Err("the step has no implementation".into())
    }
}
fn unfinished<V: Value>(name: impl Into<Name>) -> Step<V> {
    Step::with_impl(name, Unfinished).max_retries(0)
}

/// The options of [`Step`] for builders that have the step in the field `step`.
macro_rules! step_options {
    ($type:ident) => {
        impl<V: $crate::Value> $type<V> {
            /// Sets options of the step itself, for example with [`Step::when`](crate::Step::when).
            pub fn configure(mut self, f: impl FnOnce($crate::Step<V>) -> $crate::Step<V>) -> Self {
                self.step = f(self.step);
                self
            }
            pub fn argument(
                self,
                name: impl Into<$crate::Name>,
                template: impl Into<$crate::Template<V>>,
            ) -> Self {
                self.configure(|step| step.argument(name, template))
            }
            /// Runs the step after another one, without using its result.
            pub fn wait_for(self, step: impl Into<$crate::Name>) -> Self {
                self.configure(|own| own.wait_for(step))
            }
        }
    };
}
use step_options;
