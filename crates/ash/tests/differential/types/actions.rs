//! Attributes, arguments and generic actions with the types, like `actions.exs`.

use super::codec::{decode, decode_keyword, encode, full_error};
use super::values::{safe, type_of};
use ash::ActionInput;
use ash::bulk::BulkStatus;
use ash::data_layer::ets::Ets;
use ash::prelude::*;
use ash::resource::action_impl::action_fn;
use ash::resource::change::builtins::set_attribute;
use ash::resource::{
    Accept, Action, ActionStep, ActionType, Argument, Attribute, BulkStrategy, ChangeDef,
    DefaultAction, ResourceDsl,
};
use ash::{DomainRef, Keyword, Resource, TypeRef};
use serde_json::{Value as Json, json};

domain! {
    Things, name: "Types.Domain", validate_config_inclusion?: false;

    resources {
        allow_unregistered? true
    }
}

fn define(index: usize, type_: &TypeRef, constraints: &Keyword) -> Option<Resource> {
    let given = Argument { constraints: constraints.clone(), ..Argument::new("given", type_) };
    let from_argument = Action::create("from_argument").tap(|action| {
        action.accept = Some(Accept::Names(vec![]));
        action.arguments.push(given.clone());
        let change = set_attribute("value", ash::expr!(^arg(:given)), Keyword::new());
        action.steps.push(ActionStep::Change(ChangeDef::new(change)));
    });
    let echo = Action::generic("echo").tap(|action| {
        action.returns = Some(type_.clone());
        action.constraints = constraints.clone();
        action.allow_nil = true;
        action.arguments.push(given.clone());
        action.run = Some(action_fn(|input: &ActionInput, _: &Context| {
            Ok(input.get_argument("given").clone())
        }));
    });
    let value = Attribute { public: true, ..Attribute::new("value", type_.clone()) };
    ResourceDsl::new(format!("Types.Thing{index}").as_str())
        .tap(|dsl| {
            dsl.data_layer = Some(&Ets);
            dsl.domain = Some(DomainRef::of::<Things>());
            dsl.validate_domain_inclusion = false;
            dsl.default_accept = Some(Accept::from(["value"]));
        })
        .add(Attribute::uuid_primary_key("id"))
        .add(Attribute { constraints: constraints.clone(), ..value })
        .add(DefaultAction::new(ActionType::Read))
        .add(DefaultAction::new(ActionType::Create))
        .add(DefaultAction::new(ActionType::Update))
        .add(from_argument)
        .add(Action::update("one_by_one").tap(|action| action.require_atomic = false))
        .add(echo)
        .build()
        .ok()
}

type Outcome = Result<Result<Value, AshError>, Json>;
fn result(outcome: &Outcome) -> Json {
    match outcome {
        Ok(Ok(value)) => encode(value),
        Ok(Err(error)) => {
            json!({ "error": full(error), "class": error.name().rsplit('.').next() })
        }
        Err(raised) => raised.clone(),
    }
}
fn full(error: &AshError) -> Vec<Json> {
    match error.is_class() {
        true => error.errors().iter().map(full_error).collect(),
        false => vec![full_error(error)],
    }
}

pub fn group(input: &Json, index: usize) -> Json {
    let invalid = json!({ "invalid": true });
    if input.get("type").is_none() {
        return invalid;
    }
    let constraints = match &input["constraints"] {
        Json::Array(_) => Keyword::new(),
        constraints => decode_keyword(&constraints["kw"]),
    };
    let type_ = type_of(&input["type"]);
    let resource = safe(|| define(index, &type_, &constraints));
    let Ok(Some(resource)) = resource else { return invalid };
    let create = |action: &str, input: Map| {
        ash::create(Changeset::for_create(resource, action, input, ()), ())
    };
    let mut previous = create("create", Map::new()).unwrap();
    let mut values = vec![];
    for value in input["values"].as_array().into_iter().flatten().map(decode) {
        let input = |name: &str| Map::from_iter([(Value::atom(name), value.clone())]);
        let field = |record: Record| record.value("value");
        let created = safe(|| create("create", input("value")));
        let stored = match &created {
            Ok(Ok(record)) => safe(|| ash::get(resource, record.value("id"), ())),
            _ => created.clone(),
        };
        let argument = safe(|| create("from_argument", input("given")));
        let update = safe(|| {
            let changeset = Changeset::for_update(&previous, "one_by_one", input("value"), ());
            let changed = changeset.changing_attribute("value");
            let updated = safe(|| ash::update(changeset, ()));
            json!({ "changed": changed, "result": result(&updated.map(|it| it.map(field))) })
        });
        let atomic = safe(|| {
            let query = Query::new(resource).filter(ash::expr!(id == ^previous.value("id")));
            let result = ash::bulk_update(
                query,
                "update",
                input("value"),
                ash::opts!(strategy: &[BulkStrategy::Atomic], return_records: true, return_errors: true),
            );
            match result.status {
                BulkStatus::Success => encode(&field(result.records.unwrap().remove(0))),
                _ => {
                    let errors = result.errors.unwrap_or_default();
                    json!({ "error": errors.iter().flat_map(full).collect::<Vec<_>>() })
                }
            }
        });
        // Puts the old value back, unless it was not valid.
        let _ = ash::seed::update(&previous, ash::map! { value: previous.value("value") }, ());
        let echo = safe(|| {
            ash::run_action(ActionInput::for_action(resource, "echo", input("given"), ()), ())
        });
        let of_record = |outcome: &Result<Result<Record, AshError>, Json>| {
            result(&outcome.clone().map(|outcome| outcome.map(field)))
        };
        let mut results = json!({
            "create": of_record(&created),
            "argument": of_record(&argument),
            "update": update.unwrap_or_else(|raised| raised),
            "atomic": atomic.unwrap_or_else(|raised| raised),
            "echo": result(&echo),
        });
        let read = of_record(&stored);
        if read != results["create"] {
            results["stored"] = read;
        }
        values.push(results);
        if let Ok(Ok(record)) = stored
            && !record.value("value").is_nil()
        {
            previous = record;
        }
    }
    json!({ "values": values })
}
