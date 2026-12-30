//! The resources of `tools/differential/concurrency/resources.exs`.
//!
//! All of them have the same attributes and actions. `Account` and `Entry` share a transaction group,
//! `Stock` has another one, `Plain` has none, and `Vault` and `Item` are in Mnesia. The actions whose
//! name starts with `act` run the operations of the scenario in their hooks.

use super::encode;
use super::worker::{self, Json, hooks, is, log, run};
use ash::changeset::{AfterAction, AroundActionOk, BeforeAction};
use ash::data_layer::mnesia::Mnesia;
use ash::notifier::{Notification, Notifier};
use ash::prelude::*;
use ash::process::is_rolled_back;
use ash::resource::Action;
use ash::resource::action_impl::{ActionImpl, ActionResult};
use ash::resource::change::Change;
use ash::resource::preparation::Preparation;
use ash::resource::validation::SubjectKind;
use ash::{ActionInput, callbacks};
use serde_json::json;
use std::sync::Arc;

pub struct Recorder;
impl Notifier for Recorder {
    fn notify(&self, notification: &Notification) {
        let resource = notification.resource.map(encode::name);
        let id = notification.data.as_ref().map(|data| data.value("id"));
        let id = id.and_then(|id| id.as_int()).map(|id| id as i64);
        let mut entry = vec![json!(resource), json!(notification.action_name()), json!(id)];
        if let Some(from) = notification.metadata.get_atom("from") {
            entry.push(json!(from.to_string()));
        }
        log("notified", entry.into());
    }
}

fn each<T>(subject: T, hooks: &Json, name: &str, add: impl Fn(T, Arc<Json>) -> T) -> T {
    let hooks = hooks[name].as_array().into_iter().flatten();
    hooks.fold(subject, |subject, ops| add(subject, Arc::new(ops.clone())))
}
fn find<'a>(ops: &'a Json, op: &str) -> Option<&'a Json> {
    ops.as_array()?.iter().find(|step| is(step, op))
}
fn sent(
    resource: Resource,
    action: Option<Arc<Action>>,
    ops: &Json,
    from: &str,
) -> Vec<Notification> {
    let asked = ops.as_array().into_iter().flatten().filter(|op| is(op, "notify"));
    let notification =
        Notification { action, metadata: map! { from: from }, ..Notification::new(resource) };
    asked.map(|_| notification.clone()).collect()
}
/// The original does not run hooks after a transaction around them is given up.
fn is_unwinding<T>(result: &ash::Result<T>) -> bool {
    result.is_err() && is_rolled_back()
}
/// A record that did not come from the data layer.
fn made_up(resource: Resource, name: &str) -> Record {
    Record::new(resource).with("id", 0).with("name", name).with("n", 0).with("version", 1)
}

/// Runs the operations of the scenario in hooks.
pub struct Program;
#[callbacks]
impl Change for Program {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        let hooks = hooks(&changeset.context);
        let changeset = each(changeset, &hooks, "before_transaction", |changeset, ops| {
            changeset.before_transaction(move |changeset| run(&ops).map(|()| changeset))
        });
        let changeset = each(changeset, &hooks, "around_transaction", |changeset, ops| {
            changeset.around_transaction(move |changeset, callback| {
                run(&ops["before"])?;
                let result = callback(changeset);
                if is_unwinding(&result) {
                    return result;
                }
                run(&ops["after"])?;
                result
            })
        });
        let changeset = each(changeset, &hooks, "before_action", |changeset, ops| {
            changeset.before_action(move |mut changeset| {
                let resource = changeset.resource;
                if let Some(result) = find(&ops, "set_result") {
                    changeset = changeset.set_result(match result["error"] == true {
                        true => Err(worker::error("result")),
                        false => Ok(made_up(resource, "result")),
                    });
                }
                match run(&ops) {
                    Ok(()) => {
                        let sent = sent(resource, changeset.action.clone(), &ops, "before_action");
                        BeforeAction::with_notifications(changeset, sent)
                    }
                    Err(error) => changeset.add_error(error).into(),
                }
            })
        });
        let changeset = each(changeset, &hooks, "around_action", |changeset, ops| {
            changeset.around_action(move |changeset, callback| -> ash::Result<AroundActionOk> {
                run(&ops["before"])?;
                let result = callback(changeset);
                if is_unwinding(&result) {
                    return result;
                }
                run(&ops["after"])?;
                result
            })
        });
        let changeset = each(changeset, &hooks, "after_action", |changeset, ops| {
            changeset.after_action(move |changeset, record| {
                run(&ops)?;
                let action = changeset.action.clone();
                let sent = sent(changeset.resource, action, &ops, "after_action");
                Ok(AfterAction::with_notifications(record, sent))
            })
        });
        each(changeset, &hooks, "after_transaction", |changeset, ops| {
            changeset.after_transaction(move |changeset, result| {
                if is_unwinding(&result) {
                    return result;
                }
                log("after_transaction", encode::result(&result, encode::record));
                run(&ops)?;
                match result {
                    Err(_) if find(&ops, "rescue").is_some() => {
                        Ok(made_up(changeset.resource, "rescued"))
                    }
                    result => result,
                }
            })
        })
    }
}

/// Like [`Program`], for reads and generic actions.
pub struct QueryProgram;
impl Preparation for QueryProgram {
    fn supports(&self) -> Vec<SubjectKind> {
        vec![SubjectKind::Query, SubjectKind::ActionInput]
    }
    fn prepare(&self, query: Query, _: &Context) -> Query {
        let hooks = hooks(&query.context);
        let query = each(query, &hooks, "before_transaction", |query, ops| {
            query.before_transaction(move |query| run(&ops).map(|()| query))
        });
        let query = each(query, &hooks, "around_transaction", |query, ops| {
            query.around_transaction(move |query, callback| {
                run(&ops["before"])?;
                let result = callback(query);
                if is_unwinding(&result) {
                    return result;
                }
                run(&ops["after"])?;
                result
            })
        });
        let query = each(query, &hooks, "before_action", |query, ops| {
            query.before_action(move |mut query| {
                let resource = query.resource;
                if let Some(result) = find(&ops, "set_result") {
                    query = query.set_result(match result["error"] == true {
                        true => Err(worker::error("result")),
                        false => Ok(vec![made_up(resource, "result")]),
                    });
                }
                match run(&ops) {
                    Ok(()) => {
                        let sent = sent(resource, query.action.clone(), &ops, "before_action");
                        BeforeAction::with_notifications(query, sent)
                    }
                    Err(error) => query.add_error(error).into(),
                }
            })
        });
        let query = each(query, &hooks, "authorize_results", |query, ops| {
            query.authorize_results(move |_, records| run(&ops).map(|()| records))
        });
        let query = each(query, &hooks, "after_action", |query, ops| {
            query.after_action(move |query, records| {
                run(&ops)?;
                let sent = sent(query.resource, query.action.clone(), &ops, "after_action");
                Ok(AfterAction::with_notifications(records, sent))
            })
        });
        each(query, &hooks, "after_transaction", |query, ops| {
            query.after_transaction(move |query, result| {
                if is_unwinding(&result) {
                    return result;
                }
                log("after_transaction", encode::result(&result, |r| encode::records(r)));
                run(&ops)?;
                match result {
                    Err(_) if find(&ops, "rescue").is_some() => {
                        Ok(vec![made_up(query.resource, "rescued")])
                    }
                    result => result,
                }
            })
        })
    }
    fn prepare_input(&self, input: ActionInput, _: &Context) -> ActionInput {
        let hooks = hooks(&input.context);
        let input = each(input, &hooks, "before_transaction", |input, ops| {
            input.before_transaction(move |input| run(&ops).map(|()| input))
        });
        let input = each(input, &hooks, "around_transaction", |input, ops| {
            input.around_transaction(move |input, callback| {
                run(&ops["before"])?;
                let result = callback(input);
                if is_unwinding(&result) {
                    return result;
                }
                run(&ops["after"])?;
                result
            })
        });
        let input = each(input, &hooks, "before_action", |input, ops| {
            input.before_action(move |input| match run(&ops) {
                Ok(()) => {
                    let sent = sent(input.resource, input.action.clone(), &ops, "before_action");
                    BeforeAction::with_notifications(input, sent)
                }
                Err(error) => input.add_error(error).into(),
            })
        });
        let input = each(input, &hooks, "after_action", |input, ops| {
            input.after_action(move |input, value| {
                run(&ops)?;
                let sent = sent(input.resource, input.action.clone(), &ops, "after_action");
                Ok(AfterAction::with_notifications(value, sent))
            })
        });
        each(input, &hooks, "after_transaction", |input, ops| {
            input.after_transaction(move |_, result| {
                if is_unwinding(&result) {
                    return result;
                }
                log("after_transaction", encode::result(&result, |value| json!(value.to_string())));
                run(&ops)?;
                match result {
                    Err(_) if find(&ops, "rescue").is_some() => Ok(0.into()),
                    result => result,
                }
            })
        })
    }
}

pub struct Run;
impl ActionImpl for Run {
    fn run(&self, input: &ActionInput, _: &Context) -> ash::Result<ActionResult> {
        let ops = &hooks(&input.context)["run"];
        run(ops)?;
        let notifications = sent(input.resource, input.action.clone(), ops, "run");
        Ok(ActionResult { value: 7.into(), notifications })
    }
}

/// Reads the record again with a lock, and adds to what it finds.
fn add_under_lock(changeset: Changeset, _: &Context) -> Changeset {
    changeset.before_action(|changeset| {
        let by = changeset.get_argument("by").as_int().unwrap();
        let n = changeset.data_record().unwrap().value("n").as_int().unwrap();
        changeset.force_change_attribute("n", n + by)
    })
}
fn unchanged(changeset: Changeset, _: &Context) -> Changeset {
    changeset
}

resource_fragment! {
    pub Common;

    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true, writable?: true
        attribute :name, :string, public?: true
        attribute :n, :integer, public?: true, default: 0
        attribute :version, :integer, public?: true, default: 1, allow_nil?: false
        attribute :ref, :integer, public?: true
    }
    actions {
        default_accept [:id, :name, :n, :ref]
        defaults [:read]
        read :tx { transaction? true }
        read :act_read { transaction? false  prepare QueryProgram }
        read :act_read_tx { transaction? true  prepare QueryProgram }
        read :act_read_hasty { timeout 50  prepare QueryProgram }
        create :create { primary? true }
        create :act_create { change Program }
        update :update { primary? true }
        update :slow_update { require_atomic? false  change unchanged }
        update :bump {
            argument :by, :integer, default: 1
            change atomic_update(:n, expr(n + ^arg(:by)))
        }
        update :slow_bump {
            require_atomic? false
            argument :by, :integer, default: 1
            change atomic_update(:n, expr(n + ^arg(:by)))
            change unchanged
        }
        update :locked_bump {
            require_atomic? false
            argument :by, :integer, default: 1
            change get_and_lock_for_update()
            change add_under_lock
        }
        update :versioned { change optimistic_lock(:version) }
        update :slow_versioned {
            require_atomic? false
            change optimistic_lock(:version)
            change unchanged
        }
        update :act_update { require_atomic? false  change Program }
        update :act_touching {
            require_atomic? false
            touches_resources [Stock]
            change Program
        }
        update :act_touching_item {
            require_atomic? false
            touches_resources [Item]
            change Program
        }
        destroy :destroy { primary? true }
        destroy :act_destroy { require_atomic? false  change Program }
        action :act_run, :integer { transaction? false  prepare QueryProgram  run Run }
        action :act_run_tx, :integer { transaction? true  prepare QueryProgram  run Run }
    }
}

resource! {
    pub Account, domain: Locks, data_layer: Ets, fragments: [Common], simple_notifiers: [Recorder], name: "Locks.Account";
    ets { transaction_group :bank }
    identities { identity :by_name, [:name] }
}
resource! {
    pub Entry, domain: Locks, data_layer: Ets, fragments: [Common], simple_notifiers: [Recorder], name: "Locks.Entry";
    ets { transaction_group :bank }
    identities { identity :by_name, [:name] }
}
resource! {
    pub Stock, domain: Locks, data_layer: Ets, fragments: [Common], simple_notifiers: [Recorder], name: "Locks.Stock";
    ets { transaction_group :shop }
    identities { identity :by_name, [:name] }
}
resource! {
    pub Plain, domain: Locks, data_layer: Ets, fragments: [Common], simple_notifiers: [Recorder], name: "Locks.Plain";
    identities { identity :by_name, [:name], pre_check_with: Locks }
}
resource! {
    pub Vault, domain: Locks, data_layer: Mnesia, fragments: [Common], simple_notifiers: [Recorder], name: "Locks.Vault";
    identities { identity :by_name, [:name], pre_check_with: Locks }
}
resource! {
    pub Item, domain: Locks, data_layer: Mnesia, fragments: [Common], simple_notifiers: [Recorder], name: "Locks.Item";
    identities { identity :by_name, [:name], pre_check_with: Locks }
}
domain! {
    pub Locks, name: "Locks.Domain";
    resources { allow_unregistered? true }
}

domain! {
    pub Hasty, name: "Locks.Hasty";
    execution { timeout 50 }
    resources { allow_unregistered? true }
}

pub const ETS: [fn() -> Resource; 4] =
    [Account::resource, Entry::resource, Stock::resource, Plain::resource];
pub const MNESIA: [fn() -> Resource; 2] = [Vault::resource, Item::resource];

pub fn resources() -> Vec<Resource> {
    ETS.iter().chain(&MNESIA).map(|resource| resource()).collect()
}
pub fn resource(name: &str) -> Resource {
    let found = resources().into_iter().find(|resource| encode::name(*resource) == name);
    found.unwrap_or_else(|| panic!("no resource {name}"))
}
