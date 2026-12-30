//! Steps that read records.

use super::step::{Call, Kind, Loads, Shared, Source, TakesInput, collect_as};
use super::{ActionStep, Outcome, Step};
use crate::resource::ActionType;
use crate::{Atom, FromValue, Map, Opts, Query, Resource, Result, Value};
use ::reactor::{Name, Part};

fn query(call: &Call<'_>) -> Result<Query> {
    let query = Query::new(call.shared.resource);
    Ok(query.for_read(call.shared.action, call.input()?, call.subject_opts()?))
}
fn read_one_record(call: &Call<'_>, query: Query, not_found: bool) -> Result<Outcome<Value>> {
    let opts: Opts = call.action_opts()?.not_found_error(not_found);
    Ok(Outcome::done(crate::read_one(query, opts)?))
}

/// See [`read`].
#[derive(Clone, Copy, Debug)]
pub struct Read;
/// Runs a read action. The result is a list of records, or a [`Page`](crate::page::Page).
pub fn read(name: impl Into<Name>, resource: impl Into<Resource>) -> ActionStep<Read> {
    ActionStep::new(name, resource, Read)
}
impl TakesInput for Read {}
impl Loads for Read {}
impl Kind for Read {
    const NAME: &'static str = "read";
    const STEP: &'static str = "Ash.Reactor.ReadStep";
    const TYPE: ActionType = ActionType::Read;

    fn run(&self, call: &Call<'_>) -> Result<Outcome<Value>> {
        Ok(Outcome::done(crate::read(query(call)?, call.action_opts()?)?))
    }
}

/// See [`read_one`].
#[derive(Clone, Copy, Debug, Default)]
pub struct ReadOne {
    fail_on_not_found: bool,
}
/// Runs a read action that returns at most one record. The result is the record or `nil`.
pub fn read_one(name: impl Into<Name>, resource: impl Into<Resource>) -> ActionStep<ReadOne> {
    ActionStep::new(name, resource, ReadOne::default())
}
impl TakesInput for ReadOne {}
impl Loads for ReadOne {}
impl ActionStep<ReadOne> {
    /// Fails when there is no record.
    pub fn fail_on_not_found(mut self, fail: bool) -> Self {
        self.kind.fail_on_not_found = fail;
        self
    }
}
impl Kind for ReadOne {
    const NAME: &'static str = "read_one";
    const STEP: &'static str = "Ash.Reactor.ReadOneStep";
    const TYPE: ActionType = ActionType::Read;

    fn run(&self, call: &Call<'_>) -> Result<Outcome<Value>> {
        read_one_record(call, query(call)?, self.fail_on_not_found)
    }
}

/// See [`get`].
#[derive(Clone, Default)]
pub struct Get {
    by: Vec<(Atom, Source)>,
    fail_on_not_found: bool,
}
/// Reads the record with the given values of some fields. The result is the record or `nil`.
///
/// ```
/// use ash::prelude::*;
/// use ash::reactor::{self, get, input};
/// # resource! {
/// #     pub User, domain: Accounts, data_layer: Ets;
/// #     attributes { uuid_primary_key :id  attribute :email, :string, public?: true }
/// #     actions { defaults [:read, create: :*] }
/// # }
/// # domain! { pub Accounts; resources { resource User } }
///
/// # fn main() -> ash::Result<()> {
/// # ash::create_input(User, map! { email: "a@example.com" }, ())?;
/// let find = reactor::builder("find_user")
///     .input("email")
///     .step(get("user", User).by("email", input("email")).fail_on_not_found(true))
///     .build()?;
/// let user = reactor::run(&find, map! { email: "a@example.com" }, ())?;
/// assert_eq!(user.field("email"), "a@example.com".into());
/// assert!(reactor::run(&find, map! { email: "nobody" }, ()).is_err());
/// # Ok(())
/// # }
/// ```
pub fn get(name: impl Into<Name>, resource: impl Into<Resource>) -> ActionStep<Get> {
    ActionStep::new(name, resource, Get::default())
}
impl TakesInput for Get {}
impl Loads for Get {}
impl ActionStep<Get> {
    /// Requires a field to have a value.
    pub fn by(mut self, field: impl Into<Atom>, source: impl Into<Source>) -> Self {
        self.kind.by.push((field.into(), source.into()));
        self
    }
    /// Fails when there is no record.
    pub fn fail_on_not_found(mut self, fail: bool) -> Self {
        self.kind.fail_on_not_found = fail;
        self
    }
}
impl Kind for Get {
    const NAME: &'static str = "get";
    const STEP: &'static str = "Ash.Reactor.GetStep";
    const TYPE: ActionType = ActionType::Read;

    fn check(&self, step: &Shared) -> Result<(), String> {
        if self.by.is_empty() {
            return Err(format!(
                "The get step `:{}` is invalid: At least one lookup field must be specified in \
                 `by`.",
                step.name
            ));
        }
        Ok(())
    }
    fn prepare(&mut self, step: &mut Step<Value>) -> Vec<Step<Value>> {
        let name = Name::composite([Part::from("__by__"), Part::from(&step.name)]);
        step.arguments.push(super::Argument::new("by", super::result(&name)));
        vec![collect_as(name, std::mem::take(&mut self.by))]
    }
    fn run(&self, call: &Call<'_>) -> Result<Outcome<Value>> {
        let by = Map::from_value(call.arguments.value("by"))?;
        let query = crate::code_interface::apply_get_by_filter(query(call)?, &by);
        read_one_record(call, query, self.fail_on_not_found)
    }
}
