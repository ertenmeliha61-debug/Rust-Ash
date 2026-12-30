//! The step that loads data on records.

use super::step::{Source, load_statement, opts_for_step, unfinished};
use super::{Arguments, Context, DefaultDomain, IntoSteps, Outcome, Step, StepError, StepImpl};
use crate::page::Page;
use crate::{AshError, Domain, Map, Opts, Record, Result, Value};
use ::reactor::Name;
use std::sync::Arc;

/// See [`load`].
pub struct LoadStep {
    step: Step<Value>,
    options: Options,
}
#[derive(Clone, Copy, Default)]
struct Options {
    domain: Option<Domain>,
    authorize: Option<bool>,
    lazy: Option<bool>,
    reuse_values: Option<bool>,
    strict: Option<bool>,
}
/// Loads data on a record, a list of records or a page, for example the result of another step.
///
/// ```
/// use ash::prelude::*;
/// use ash::reactor::{self, load, read_one, result};
/// # resource! {
/// #     pub Post, domain: Blog, data_layer: Ets;
/// #     attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
/// #     calculations { calculate :shout, :string, expr(title <> "!") }
/// #     actions { defaults [:read, create: :*] }
/// # }
/// # domain! { pub Blog; resources { resource Post } }
///
/// # fn main() -> ash::Result<()> {
/// # ash::create_input(Post, map! { title: "Hello" }, ())?;
/// let shout = reactor::builder("shout")
///     .step(read_one("post", Post))
///     .step(load("with_shout", result("post"), LoadStatement::from(["shout"])))
///     .build()?;
/// assert_eq!(reactor::run(&shout, (), ())?.field("shout"), "Hello!".into());
/// # Ok(())
/// # }
/// ```
pub fn load(
    name: impl Into<Name>,
    records: impl Into<Source>,
    load: impl Into<Source>,
) -> LoadStep {
    let step = unfinished(name)
        .with_argument(records.into().into_argument("records"))
        .with_argument(load.into().into_argument("load"));
    LoadStep { step, options: Options::default() }
}
impl LoadStep {
    /// Sets options of the step itself, for example with [`Step::when`].
    pub fn configure(mut self, f: impl FnOnce(Step<Value>) -> Step<Value>) -> Self {
        self.step = f(self.step);
        self
    }
    /// Runs the step after another one, without using its result.
    pub fn wait_for(self, step: impl Into<Name>) -> Self {
        self.configure(|own| own.wait_for(step))
    }
    /// Who loads the data, in place of the actor of the reactor.
    pub fn actor(self, actor: impl Into<Source>) -> Self {
        self.configure(|step| step.with_argument(actor.into().into_argument("actor")))
    }
    pub fn tenant(self, tenant: impl Into<Source>) -> Self {
        self.configure(|step| step.with_argument(tenant.into().into_argument("tenant")))
    }
    /// A map to use as the context.
    pub fn context(self, context: impl Into<Source>) -> Self {
        self.configure(|step| step.with_argument(context.into().into_argument("context")))
    }
    pub fn domain(mut self, domain: Domain) -> Self {
        self.options.domain = Some(domain);
        self
    }
    /// Whether to run authorizers.
    pub fn authorize(mut self, authorize: bool) -> Self {
        self.options.authorize = Some(authorize);
        self
    }
    /// Only load what is not loaded yet.
    pub fn lazy(mut self, lazy: bool) -> Self {
        self.options.lazy = Some(lazy);
        self
    }
    /// Use loaded values for calculations that need them.
    pub fn reuse_values(mut self, reuse_values: bool) -> Self {
        self.options.reuse_values = Some(reuse_values);
        self
    }
    /// Only select the fields that the load statement names.
    pub fn strict(mut self, strict: bool) -> Self {
        self.options.strict = Some(strict);
        self
    }
}
impl StepImpl<Value> for Options {
    fn run(
        &self,
        arguments: &Arguments<Value>,
        context: &Context,
    ) -> Result<Outcome<Value>, StepError> {
        let records = arguments.value("records");
        let domain = self.domain.or_else(|| default_domain(&records, context));
        let mut opts = opts_for_step(arguments, context, domain, self.authorize);
        opts.lazy = self.lazy;
        opts.reuse_values = self.reuse_values;
        opts.strict = self.strict;
        if let Some(context) = arguments.get("context").and_then(Value::as_map) {
            opts.context = Some(Map::clone(context));
        }
        let load = load_statement(&arguments.value("load"))?;
        Ok(Outcome::done(load_on(records, load, opts)?))
    }
    fn describe(&self) -> String {
        "Ash.Reactor.LoadStep".into()
    }
}
/// The default domain of the reactor, for records whose resource has none.
fn default_domain(records: &Value, context: &Context) -> Option<Domain> {
    let resource = match records {
        Value::Record(record) => Some(record.resource),
        Value::List(items) => items.first().and_then(Value::as_record).map(|r| r.resource),
        Value::Opaque(opaque) => {
            opaque.downcast_ref::<Page>().and_then(|page| Some(page.results.first()?.resource))
        }
        _ => None,
    };
    let default = context.data::<DefaultDomain>().map(|default| default.0);
    default.filter(|_| resource.is_some_and(|resource| resource.domain().is_none()))
}
fn load_on(records: Value, load: crate::LoadStatement, opts: Opts) -> Result<Value> {
    Ok(match records {
        Value::Nil => Value::Nil,
        Value::Record(record) => crate::load(Arc::unwrap_or_clone(record), load, opts)?.into(),
        Value::List(items) => {
            let records: Vec<Record> = Arc::unwrap_or_clone(items)
                .into_iter()
                .map(<Record as crate::FromValue>::from_value)
                .collect::<Result<_>>()?;
            crate::load(records, load, opts)?.into()
        }
        Value::Opaque(opaque) if opaque.downcast_ref::<Page>().is_some() => {
            let page = opaque.downcast_ref::<Page>().cloned();
            crate::load(page.expect("it was checked before"), load, opts)?.into()
        }
        other => {
            return Err(AshError::framework(format!("can not load anything on {other:?}")));
        }
    })
}
impl IntoSteps<Value> for LoadStep {
    fn into_steps(self) -> Result<Vec<Step<Value>>, StepError> {
        let LoadStep { mut step, options } = self;
        step.implementation = Arc::new(options);
        Ok(vec![step])
    }
}
