//! What changes, validations, preparations and checks do, in a few words.
//!
//! Those of Ash are known by their names and options. For others, the name of the type says it.

use crate::blueprint::{Failure, Opt, Step, StepKind};
use crate::known::Known;
use crate::phrases::{Filling, Several, Text, all, any};
use crate::{phrases, text};
use ash::expr::Template;
use ash::resource::RelationshipType;
use ash::resource::change::Change;
use ash::resource::preparation::Preparation;
use ash::resource::validation::Validation;
use ash::{Expr, Keyword, Resource, Value};
use ash_api::Status;

pub fn failure(status: Status, code: &'static str, message: impl Into<Option<String>>) -> Failure {
    Failure { status: status.http_code(), code, message: message.into() }
}
pub fn invalid(message: impl Into<Option<String>>) -> Failure {
    failure(Status::Invalid, "invalid", message)
}
/// Somebody else has changed or destroyed the record.
pub fn conflict() -> Failure {
    failure(Status::Conflict, "conflict", "it was changed in the meantime".to_owned())
}
pub fn not_found() -> Failure {
    failure(Status::NotFound, "not_found", "not found".to_owned())
}

/// The name of a type of the developer. Closures have none.
pub fn type_name(name: &str) -> Text {
    text::words(name).map_or_else(|| phrases::A_FUNCTION.into(), Text::Own)
}
/// For something that Ash knows nothing about.
fn custom(kind: StepKind, name: &str, opts: &Keyword) -> Step {
    let options = opts.iter().filter(|(_, value)| says_something(value));
    Step {
        options: options.map(option).collect(),
        type_name: Some(name.to_owned()),
        ..Step::new(kind, type_name(name))
    }
}
fn option((name, value): &(ash::Atom, Value)) -> Opt {
    Opt::new(name.to_string(), text::value(value))
}
fn says_something(value: &Value) -> bool {
    match value {
        Value::Nil | Value::Bool(false) => false,
        Value::List(items) => !items.is_empty(),
        Value::Keyword(items) => !items.is_empty(),
        _ => true,
    }
}
/// The options with these names, when they say something.
fn options(opts: &Keyword, names: &[&str]) -> Vec<Opt> {
    let given = names.iter().filter_map(|name| Some((*name, opts.get(*name)?)));
    let given = given.filter(|(_, value)| says_something(value));
    given.map(|(name, value)| Opt::new(name.to_owned(), text::value(value))).collect()
}

/// `Set status to :shipped`, and the expression when it is one.
fn set(attribute: &str, given: &Value) -> (Text, Option<String>) {
    let to =
        |what: Filling| (phrases::SET_TO.with([("name", attribute.into()), ("value", what)]), None);
    match given {
        Value::Function(function) => match &*function.name {
            "DateTime.utc_now" => to(phrases::NOW.into()),
            "Ash.UUID.generate" | "Ash.UUIDv7.generate" => to(phrases::NEW_UUID.into()),
            _ => to(phrases::FUNCTION_RESULT.into()),
        },
        Value::Expr(expr) => match &**expr {
            Expr::Template(Template::Arg(name)) => {
                to(phrases::ARGUMENT.with([("name", name.to_string().into())]).into())
            }
            Expr::Template(Template::Actor(path)) if path.is_empty() => to(phrases::ACTOR.into()),
            Expr::Template(Template::Actor(path)) => {
                let path: Vec<String> = path.iter().map(ToString::to_string).collect();
                to(phrases::ACTOR_FIELD.with([("name", path.join(".").into())]).into())
            }
            Expr::Template(Template::Tenant) => to(phrases::TENANT.into()),
            expr => {
                let title = phrases::CALCULATE.with([("name", attribute.into())]);
                (title, Some(format!("{expr:?}")))
            }
        },
        given => {
            let written = text::value(given);
            match written.chars().count() > 40 {
                true => (phrases::SET.with([("name", attribute.into())]), Some(written)),
                false => to(written.into()),
            }
        }
    }
}

pub fn change(change: &dyn Change, resource: Resource, known: &Known) -> Step {
    let (name, opts) = (change.name(), change.opts());
    let atom = |name: &str| opts.get_atom(name).map(|name| name.to_string()).unwrap_or_default();
    let named = |name: &str| [("name", Filling::from(atom(name)))];
    let targets = || [("names", all(text::names(&opts.fetch("target"))))];
    let new = |title: Text| Step::new(StepKind::Change, title);
    let detail = |name: &str| opts.get(name).map(text::value);
    let destination = |label: &'static str| {
        let destination = resource.related(&[opts.get_atom("relationship")?])?;
        known.resource_link(destination, label)
    };
    // The records that connect both sides of a `many_to_many`
    let through = |label: &'static str| {
        let relationship = resource.relationship(opts.get_atom("relationship")?)?;
        known.resource_link(relationship.through?.try_get()?, label)
    };
    let of_relationship = |phrase: phrases::Phrase, label: &'static str| Step {
        links: destination(label)
            .into_iter()
            .chain(through(label).filter(|_| label == "manages"))
            .collect(),
        ..new(phrase.with(named("relationship")))
    };
    match name.as_str().strip_prefix("Ash.Resource.Change.").unwrap_or_default() {
        "SetAttribute" => {
            let attribute = atom("attribute");
            let (title, detail) = match resource.is_sensitive(attribute.as_str()) {
                true => (phrases::SET.with(named("attribute")), None),
                false => set(&attribute, &opts.fetch("value")),
            };
            let mut conditions = vec![];
            if opts.get_bool("set_when_nil?") == Some(false) {
                conditions.push(phrases::VALUE_IS_THERE.into());
            }
            if opts.get_bool("new?") == Some(true) {
                conditions.push(phrases::NOT_SET_YET.with(named("attribute")));
            }
            Step { detail, conditions, ..new(title) }
        }
        "Atomic" | "AtomicSet" => {
            let (title, detail) = set(&atom("attribute"), &opts.fetch("expr"));
            Step { detail, ..new(title) }
        }
        "Increment" => {
            let amount = text::value(&opts.fetch("amount"));
            let values = [("name", atom("attribute").into()), ("amount", amount.into())];
            Step {
                options: options(&opts, &["overflow_limit"]),
                ..new(phrases::INCREASE.with(values))
            }
        }
        "OptimisticLock" => Step {
            failure: Some(conflict()),
            options: options(&opts, &["attribute"]),
            ..new(phrases::REFUSE_OUTDATED.into())
        },
        "PreventChange" => new(phrases::KEEP.with(named("field"))),
        "UpdateChange" => new(phrases::CHANGE_WITH_FUNCTION.with(named("attribute"))),
        "BeforeAction" | "AfterAction" | "BeforeTransaction" | "AfterTransaction" => {
            Step::new(StepKind::Hook, phrases::A_FUNCTION)
        }
        "Function" => new(phrases::A_FUNCTION.into()),
        "DebugLog" => new(phrases::WRITE_LOG.into()),
        "Filter" => Step {
            detail: detail("filter"),
            failure: Some(conflict()),
            ..Step::new(StepKind::Filter, phrases::ONLY_MATCHING_RECORD)
        },
        "Load" => new(phrases::LOAD.with(targets())),
        "Select" => new(phrases::SELECT.with(targets())),
        "SetContext" => Step { detail: detail("context"), ..new(phrases::SET_CONTEXT.into()) },
        "GetAndLock" | "GetAndLockForUpdate" => {
            Step { failure: Some(not_found()), ..Step::new(StepKind::Read, phrases::LOCK) }
        }
        "ManageRelationship" => {
            let given = opts.get_keyword("opts").cloned().unwrap_or_default();
            let given = given.iter().filter(|(_, value)| says_something(value));
            let mut options: Vec<Opt> = given.map(option).collect();
            if atom("argument") != atom("relationship") {
                options.insert(0, Opt::new(phrases::OPTION_ARGUMENT, atom("argument")));
            }
            let failure = Some(invalid(None));
            Step { options, failure, ..of_relationship(phrases::MANAGE, "manages") }
        }
        "RelateActor" => Step {
            options: options(&opts, &["field"]),
            failure: (opts.get_bool("allow_nil?") != Some(true)).then(|| invalid(None)),
            // Any other relationship is in the record of the actor.
            ..of_relationship(
                phrases::RELATE_ACTOR,
                match resource.relationship(opts.get_atom("relationship").unwrap_or(name)) {
                    Some(one) if one.type_ != RelationshipType::BelongsTo => "manages",
                    _ => "relates",
                },
            )
        },
        "CascadeDestroy" => Step {
            options: options(&opts, &["action", "read_action"]),
            ..of_relationship(phrases::DESTROY_RELATED, "destroys")
        },
        "CascadeUpdate" => Step {
            options: options(&opts, &["action", "copy_inputs", "read_action"]),
            ..of_relationship(phrases::UPDATE_RELATED, "updates")
        },
        "EmitSignal" => signal(&opts, known),
        _ => custom(StepKind::Change, name.as_str(), &opts),
    }
}
/// From the options of the change or preparation that emits it.
fn signal(opts: &Keyword, known: &Known) -> Step {
    let name = |key: &str| opts.get(key).map(Value::to_string).unwrap_or_default();
    let link = known.signal_link(&name("signal_module"), &name("signal"), "emits");
    Step {
        options: options(opts, &["fields", "values"]),
        links: link.into_iter().collect(),
        ..Step::new(StepKind::Signal, phrases::EMIT.with([("name", name("signal").into())]))
    }
}

/// Several steps for `build`, which can do several things.
pub fn preparation(preparation: &dyn Preparation, known: &Known) -> Vec<Step> {
    let (name, opts) = (preparation.name(), preparation.opts());
    let new = |title: Text| Step::new(StepKind::Preparation, title);
    let step = match name.as_str().strip_prefix("Ash.Resource.Preparation.").unwrap_or_default() {
        "Build" => {
            let options = opts.get_keyword("options").cloned().unwrap_or_default();
            return options.iter().map(|(name, value)| build(name.as_str(), value)).collect();
        }
        "SetContext" => {
            let detail = opts.get("context").map(text::value);
            Step { detail, ..new(phrases::SET_CONTEXT.into()) }
        }
        "BeforeAction" | "AfterAction" => Step::new(StepKind::Hook, phrases::A_FUNCTION),
        "Function" => new(phrases::A_FUNCTION.into()),
        "EmitSignal" => signal(&opts, known),
        _ => custom(StepKind::Preparation, name.as_str(), &opts),
    };
    vec![step]
}
fn build(name: &str, given: &Value) -> Step {
    let new = |title: Text| Step::new(StepKind::Preparation, title);
    let bare = || Filling::from(text::bare(given));
    let names = || match given {
        Value::List(items) if items.iter().all(|item| matches!(item, Value::Atom(_))) => {
            all(text::names(given))
        }
        _ => bare(),
    };
    match name {
        "filter" => only_matching(text::value(given)),
        "sort" => new(phrases::SORT.with([("by", bare())])),
        "default_sort" => new(phrases::SORT_BY_DEFAULT.with([("by", bare())])),
        "load" => new(phrases::LOAD.with([("names", names())])),
        "limit" => new(phrases::LIMIT.with([("number", bare())])),
        "offset" => new(phrases::OFFSET.with([("number", bare())])),
        "select" | "ensure_selected" => new(phrases::SELECT.with([("names", names())])),
        "distinct" => new(phrases::DISTINCT.with([("names", names())])),
        name => Step {
            detail: Some(text::value(given)),
            ..new(phrases::SET_OPTION.with([("name", name.into())]))
        },
    }
}
pub fn only_matching(filter: String) -> Step {
    Step { detail: Some(filter), ..Step::new(StepKind::Filter, phrases::ONLY_MATCHING) }
}

/// The message of a validation, with its variables. Empty when it has none.
pub fn message(validation: &dyn Validation) -> String {
    match validation.name().as_str() {
        "Ash.Resource.Validation.Function" => return String::new(),
        "Ash.Resource.Validation.Expression" => {
            return message_of(&validation.opts().fetch("error_expr")).unwrap_or_default();
        }
        _ => {}
    }
    let (message, vars) = validation.describe();
    text::interpolate(&message, &vars)
}
/// The text in `expr(error(InvalidAttribute, %{message: "is not enough"}))`.
fn message_of(error: &Value) -> Option<String> {
    let Expr::Call(call) = error.as_expr()? else { return None };
    let message = match call.args.get(1)? {
        Expr::Value(fields) => fields.field("message"),
        Expr::Map(fields) => {
            let is_message =
                |name: &Expr| name.as_value().and_then(Value::as_text) == Some("message");
            fields.iter().find(|(name, _)| is_message(name))?.1.as_value()?.clone()
        }
        _ => return None,
    };
    message.as_text().map(str::to_owned)
}

/// What a validation does: `Check that status is :paid`.
pub fn validation(validation: &dyn Validation) -> Text {
    let name = validation.name();
    match name.as_str() {
        // It is about what is wrong, other than all of the others.
        "Ash.Resource.Validation.Expression" => {
            let condition = text::value(&validation.opts().fetch("condition"));
            phrases::REFUSE_WHEN.with([("condition", condition.into())])
        }
        "Ash.Resource.Validation.Function" => phrases::A_FUNCTION.into(),
        name => match claim(validation) {
            Some(claim) => phrases::CHECK.with([("claim", claim.into())]),
            None => type_name(name),
        },
    }
}
/// A validation as the condition of something: `status is :paid`.
pub fn condition(validation: &dyn Validation) -> Text {
    claim(validation).unwrap_or_else(|| match validation.name().as_str() {
        "Ash.Resource.Validation.Expression" => {
            not(holds(text::value(&validation.opts().fetch("condition"))))
        }
        "Ash.Resource.Validation.Function" => phrases::FUNCTION_DECIDES.into(),
        name => holds(type_name(name).to_string()),
    })
}
/// Code, as something that is so or not.
pub fn holds(code: String) -> Text {
    phrases::HOLDS.with([("condition", code.into())])
}
fn not(claim: Text) -> Text {
    phrases::NOT.with([("claim", claim.into())])
}
/// What has to be so for a validation to pass. Nothing when only the developer knows it.
fn claim(validation: &dyn Validation) -> Option<Text> {
    let (name, opts) = (validation.name(), validation.opts());
    let name_of =
        |key: &str| Filling::from(opts.get(key).map(Value::to_string).unwrap_or_default());
    let claims = || -> Vec<Text> { validation.nested().iter().map(|v| condition(&**v)).collect() };
    match name.as_str().strip_prefix("Ash.Resource.Validation.").unwrap_or_default() {
        "All" => return Some(phrases::ALL_OF.with([("claims", Several::All(claims()).into())])),
        "Any" => return Some(phrases::ANY_OF.with([("claims", Several::Any(claims()).into())])),
        "Negate" => {
            let nested = validation.nested();
            return Some(match nested.first().and_then(|only| opposite(&**only)) {
                Some(claim) => claim,
                None => not(phrases::ALL_OF.with([("claims", Several::All(claims()).into())])),
            });
        }
        "Confirm" => {
            let values = [("name", name_of("confirmation")), ("other", name_of("field"))];
            return Some(phrases::IS_CONFIRMED.with(values));
        }
        "ActionIs" => {
            let names = any(text::names(&opts.fetch("action")));
            return Some(phrases::ACTION_IS.with([("names", names)]));
        }
        "Match" => {
            let pattern = validation.describe().1.fetch("match");
            let values = [("name", subject(&opts)?), ("pattern", text::value(&pattern).into())];
            return Some(phrases::HAS_FORMAT.with(values));
        }
        _ => {}
    }
    let (message, vars) = validation.describe();
    let compares = name == "Ash.Resource.Validation.Compare";
    // A comparison can have several limits.
    let parts: Vec<&str> =
        if compares { message.split(" and ").collect() } else { vec![message.as_str()] };
    let claims: Option<Vec<Text>> =
        parts.iter().map(|message| known_claim(message, &vars, &opts)).collect();
    let mut claims = claims?;
    Some(match claims.len() {
        1 => claims.remove(0),
        _ => phrases::ALL_OF.with([("claims", Several::All(claims).into())]),
    })
}
/// The names of what a validation is about.
fn subject(opts: &Keyword) -> Option<Filling> {
    let keys = ["attribute", "argument", "field", "attributes"];
    let names = keys.iter().find_map(|name| opts.get(*name)).map(text::names)?;
    (!names.is_empty()).then(|| all(names))
}
/// The claim behind a message of Ash.
fn known_claim(message: &str, vars: &Keyword, opts: &Keyword) -> Option<Text> {
    let var = |name: &str| {
        // A text is easier to recognize with its quotes, which only the options still have.
        let given = opts.get(name).or_else(|| vars.get(name)).cloned().unwrap_or_default();
        Filling::from(match given {
            Value::Str(text) if name != "value" => text.to_string(),
            given => text::value(&given),
        })
    };
    let name = || subject(opts);
    let compared = |phrase: phrases::Phrase, value: &str| {
        Some(phrase.with([("name", name()?), ("value", var(value))]))
    };
    let named = |phrase: phrases::Phrase| Some(phrase.with([("name", name()?)]));
    let size = |unit: phrases::Phrase, amount: &str| {
        let of = |name: &str| unit.with([("number", var(name))]).into();
        let length = match amount {
            "exact" => phrases::EXACTLY.with([("value", of("exact"))]),
            "min" => phrases::AT_LEAST.with([("value", of("min"))]),
            "max" => phrases::AT_MOST.with([("value", of("max"))]),
            _ => {
                let both = phrases::BETWEEN.with([("min", var("min")), ("max", var("max"))]);
                unit.with([("number", both.into())])
            }
        };
        Some(phrases::HAS_LENGTH.with([("name", name()?), ("length", length.into())]))
    };
    let count = |amount: phrases::Phrase, name: &str| {
        let count = amount.with([("value", var(name))]);
        let names = all(text::names(&vars.fetch("keys")));
        Some(phrases::OF_HAVE_VALUES.with([("count", count.into()), ("names", names)]))
    };
    let (characters, bytes) = (phrases::CHARACTERS, phrases::BYTES);
    match message {
        "must equal %{value}" => compared(phrases::EQUALS, "value"),
        "must not equal %{value}" => compared(phrases::DIFFERS, "value"),
        "must be equal to %{is_equal}" => compared(phrases::EQUALS, "is_equal"),
        "must not be equal to %{is_not_equal}" => compared(phrases::DIFFERS, "is_not_equal"),
        "must be greater than %{greater_than}" => compared(phrases::IS_GREATER, "greater_than"),
        "must be greater than or equal to %{greater_than_or_equal_to}" => {
            compared(phrases::IS_AT_LEAST, "greater_than_or_equal_to")
        }
        "must be less than %{less_than}" => compared(phrases::IS_LESS, "less_than"),
        "must be less than or equal to %{less_than_or_equal_to}" => {
            compared(phrases::IS_AT_MOST, "less_than_or_equal_to")
        }
        "expected one of %{values}" => {
            Some(phrases::IS_ONE_OF.with([("name", name()?), ("values", var("values"))]))
        }
        "must be in %{list}" => {
            Some(phrases::IS_ONE_OF.with([("name", name()?), ("values", var("list"))]))
        }
        "must be present" | "must not be nil" | "is required" => named(phrases::HAS_VALUE),
        "must be absent" | "must not be present" | "must be nil" => named(phrases::HAS_NO_VALUE),
        "must be changing" => named(phrases::CHANGES),
        "must be in a pre-flight authorization context" => Some(phrases::ONLY_ASKS.into()),
        "exactly %{exactly} of %{keys} must be present" => count(phrases::EXACTLY, "exactly"),
        "at least %{at_least} of %{keys} must be present" => count(phrases::AT_LEAST, "at_least"),
        "at most %{at_most} of %{keys} must be present" => count(phrases::AT_MOST, "at_most"),
        "must have length of exactly %{exact}" => size(characters, "exact"),
        "must have length of between %{min} and %{max}" => size(characters, "between"),
        "must have length of at least %{min}" => size(characters, "min"),
        "must have length of no more than %{max}" => size(characters, "max"),
        "must have byte size of exactly %{exact}" => size(bytes, "exact"),
        "must have byte size of between %{min} and %{max}" => size(bytes, "between"),
        "must have byte size of at least %{min}" => size(bytes, "min"),
        "must have byte size of no more than %{max}" => size(bytes, "max"),
        _ => None,
    }
}
/// The opposite of what a validation claims, when there are simple words for it.
fn opposite(validation: &dyn Validation) -> Option<Text> {
    let Text::Known(sentence) = claim(validation)? else { return None };
    let value = |name: &str| sentence.values.get(name).cloned();
    let turned = [
        (phrases::EQUALS, phrases::DIFFERS),
        (phrases::DIFFERS, phrases::EQUALS),
        (phrases::HAS_VALUE, phrases::HAS_NO_VALUE),
        (phrases::HAS_NO_VALUE, phrases::HAS_VALUE),
    ];
    let (_, other) = turned.into_iter().find(|(phrase, _)| phrase.id() == sentence.phrase)?;
    Some(match value("value") {
        Some(given) => other.with([("name", value("name")?), ("value", given)]),
        None => other.with([("name", value("name")?)]),
    })
}
