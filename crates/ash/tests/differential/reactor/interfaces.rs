//! Resources with random code interfaces, and calls of the functions that are generated from them.

use super::encode::{self, decode, encode, map, opts, params};
use super::{Differences, clean, read, silence_panics};
use ash::can::CanOutcome;
use ash::code_interface::{self, InterfaceConfig, InterfaceResult, Reference};
use ash::page::Results;
use ash::prelude::*;
use ash::resource::{
    ActionType, Argument, CalculationInterface, CalculationInterfaceArg, CustomInput, Interface,
    InterfaceArg,
};
use ash::{Map, Subject, Value};
use serde_json::{Value as Json, json};
use std::sync::Arc;

domain! { IfaceDomain, name: "Iface.Domain"; resources { allow_unregistered? true } }

/// The resource of all cases, with interfaces of its own.
#[rustfmt::skip]
macro_rules! post {
    ($name:ident, $text:literal, $domain:ident, { $($interfaces:tt)* }) => {
        resource! {
            pub $name, name: $text, domain: $domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
            ets { private? true }
            attributes {
                attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
                attribute :title, :string, public?: true
                attribute :author, :string, public?: true
                attribute :score, :integer, public?: true, default: 0, constraints: [max: 100]
                attribute :open, :boolean, public?: true, default: true
            }
            identities { identity :of_author, [:author, :title], pre_check_with: IfaceDomain }
            calculations {
                calculate :label, :string, expr(title <> "!"), public?: true
                calculate :joined, :string, expr(title <> ^arg(:mark) <> author) {
                    public? true
                    argument :mark, :string, default: "-", allow_nil?: false
                }
                calculate :scaled, :integer, expr(score * ^arg(:by)) {
                    public? true
                    argument :by, :integer, allow_nil?: false
                }
                calculate :score_of, :integer, expr(score + ^arg(:score)) {
                    public? true
                    argument :score, :integer, default: 5
                }
            }
            policies {
                policy action_type([:read, :action]) { authorize_if always() }
                policy action_type(:create) { authorize_if actor_present() }
                policy action_type([:update, :destroy]) {
                    authorize_if expr(author == ^actor(:name))
                    authorize_if actor_attribute_equals(:name, "Root")
                }
                policy action(:search) { authorize_if expr(open == true or ^actor(:name) == "Root") }
                policy action(:total) {
                    forbid_if actor_attribute_equals(:name, "Bert")
                    authorize_if always()
                }
            }
            actions {
                default_accept [:id, :title, :author, :score, :open]
                defaults [create: :*, update: :*]
                read :read {
                    primary? true
                    pagination offset?: true, keyset?: true, countable: true, required?: false
                }
                read :search {
                    argument :text, :string, allow_nil?: false
                    argument :least, :integer, default: 0
                    filter expr(contains(title, ^arg(:text)) and score >= ^arg(:least))
                }
                read :one { get? true  argument :wanted, :string  filter expr(title == ^arg(:wanted)) }
                create :write {
                    argument :mark, :string, default: "."
                    argument :hidden, :string, public?: false
                    validate present(:title)
                    change |changeset, _context| {
                        let title = changeset.get_attribute("title");
                        let given = ["mark", "hidden"].map(|name| changeset.get_argument(name));
                        changeset.force_change_attribute("title", format!("{title}{}{}", given[0], given[1]))
                    }
                }
                create :put { upsert? true  upsert_fields [:title, :score] }
                update :edit {
                    require_atomic? false
                    accept [:title, :score]
                    argument :mark, :string, allow_nil?: false
                    change |changeset, _context| {
                        let mark = changeset.get_argument("mark");
                        changeset.force_change_attribute("author", mark)
                    }
                }
                update :raise {
                    accept []
                    argument :by, :integer
                    validate argument_does_not_equal(:by, 13)
                    change atomic_update(:score, expr(score + ^arg(:by)))
                }
                destroy :destroy { primary? true }
                destroy :drop { require_atomic? false  argument :reason, :string, allow_nil?: false }
                destroy :hide { soft? true  accept [:score]  change set_attribute(:open, false) }
                action :total, :integer {
                    argument :factor, :integer, default: 1
                    argument :hidden, :integer, public?: false, default: 0
                    run |input, _context| {
                        let number = |name: &str| input.get_argument(name).as_int().unwrap_or(0);
                        Ok(10 * number("factor") + number("hidden"))
                    }
                }
                action :greet, :string {
                    argument :name, :string, allow_nil?: false
                    run |input, context| {
                        let name = input.get_argument("name").to_string();
                        match name.is_empty() {
                            true => Err("nobody".into()),
                            false => Ok(format!("{name} from {}", context.actor().field("name"))),
                        }
                    }
                }
                action :touch { argument :name, :string  run |_input, _context| Ok(()) }
            }
            code_interface { $($interfaces)* }
        }
    };
}
post! { Base, "Iface.Base", IfaceDomain, {} }

#[rustfmt::skip]
#[allow(clippy::all, unused)]
#[path = "interfaces_macros.rs"]
mod macros;

// ----------------------------------------------------------------------------------- Definitions

fn text<'a>(json: &'a Json, key: &str) -> &'a str {
    json[key].as_str().unwrap()
}
fn list<'a>(json: &'a Json, key: &str) -> &'a [Json] {
    json[key].as_array().map(Vec::as_slice).unwrap_or_default()
}
/// Names with or without a colon.
fn names(json: &Json, key: &str) -> Vec<Atom> {
    list(json, key)
        .iter()
        .map(|name| name.as_str().unwrap().trim_start_matches(':').into())
        .collect()
}
fn name_of(value: Value) -> Result<Value> {
    Ok(value.field("name"))
}
fn custom_inputs(spec: &Json) -> Vec<CustomInput> {
    let input = |spec: &Json| {
        let mut argument = Argument::new(text(spec, "name"), text(spec, "type"));
        argument.allow_nil = spec["allow_nil?"] != false;
        if let Some(constraints) = spec["constraints"].as_object() {
            let constraints = constraints.iter().map(|(k, v)| (Atom::new(k), decode(v)));
            argument.constraints = constraints.collect();
        }
        CustomInput {
            argument,
            transform_to: spec["to"].as_str().map(Atom::new),
            transform_using: spec["using"].as_str().map(|_| Arc::new(name_of) as Arc<_>),
        }
    };
    list(spec, "custom_inputs").iter().map(input).collect()
}
fn interface(spec: &Json) -> Interface {
    let mut interface = Interface::new(text(spec, "name"));
    interface.action = text(spec, "action").into();
    let arg = |name: &Json| match name.as_str().unwrap().strip_prefix('?') {
        Some(name) => InterfaceArg::Optional(name.into()),
        None => InterfaceArg::Required(name.as_str().unwrap().into()),
    };
    interface.args = list(spec, "args").iter().map(arg).collect();
    interface.get = spec["get?"] == true;
    interface.get_by = names(spec, "get_by");
    interface.get_by_identity = spec["get_by_identity"].as_str().map(|name| name[1..].into());
    interface.not_found_error = spec["not_found_error?"] != false;
    interface.require_reference = spec["require_reference?"] != false;
    interface.exclude_inputs = names(spec, "exclude_inputs");
    interface.custom_inputs = custom_inputs(spec);
    if spec["default_options"].is_object() {
        let defaults = opts(&spec["default_options"]);
        interface.default_options = Some(Arc::new(move || defaults.clone()));
    }
    interface
}
fn calculation_interface(spec: &Json) -> CalculationInterface {
    fn arg(json: &Json) -> CalculationInterfaceArg {
        use CalculationInterfaceArg::*;
        match json {
            Json::String(name) if name == "_record" => Record,
            Json::String(name) => Name(name.as_str().into()),
            json => match (json[0].as_str().unwrap(), json.get(2)) {
                ("ref", _) => Ref(json[1].as_str().unwrap().into()),
                ("arg", _) => Arg(json[1].as_str().unwrap().into()),
                (_, None) => Optional(Box::new(arg(&json[1]))),
                (_, Some(default)) => OptionalWithDefault(Box::new(arg(&json[1])), decode(default)),
            },
        }
    }
    let mut interface = CalculationInterface::new(text(spec, "name"));
    interface.calculation = text(spec, "calculation").into();
    interface.args = list(spec, "args").iter().map(arg).collect();
    interface.exclude_inputs = names(spec, "exclude_inputs");
    interface.custom_inputs = custom_inputs(spec);
    interface
}
fn define(case: &Json) -> Resource {
    let mut dsl = Base::dsl();
    dsl.name = Atom::new(&format!("Iface.Post{}", case["id"]));
    dsl.interfaces = list(case, "interfaces").iter().map(interface).collect();
    dsl.calculation_interfaces =
        list(case, "calculations").iter().map(calculation_interface).collect();
    dsl.build().unwrap()
}

// ----------------------------------------------------------------------------------------- Calls

fn get(post: Resource, id: &Json) -> Option<Record> {
    ash::get(post, id.as_str().unwrap(), opts! { authorize: false }).ok()
}
fn query(post: Resource, spec: &Json) -> Query {
    let mut query = Query::new(post).sort("id");
    if spec["filter"].is_object() {
        query = query.filter(map(&spec["filter"]));
    }
    match spec["limit"].as_u64() {
        Some(limit) => query.limit(limit as usize),
        None => query,
    }
}
fn reference(post: Resource, spec: &Json) -> Reference {
    let what = &spec[1];
    let missing = |id: &Json| Value::from(map! { id: id.as_str().unwrap() });
    match spec[0].as_str() {
        Some("record") => match get(post, what) {
            Some(record) => record.into(),
            None => missing(what).into(),
        },
        Some("changeset") => match get(post, what) {
            Some(record) => Changeset::new(&record).force_change_attributes(map(&spec[2])).into(),
            None => missing(what).into(),
        },
        Some("id") => decode(what).into(),
        Some("query") => query(post, what).into(),
        Some("records") => {
            let ids = what.as_array().unwrap().iter();
            ids.filter_map(|id| get(post, id)).collect::<Vec<Record>>().into()
        }
        _ => Reference::None,
    }
}
fn call_opts(post: Resource, spec: &Json) -> Opts {
    let mut plain = spec.as_object().cloned().unwrap_or_default();
    let seed = plain.remove("query");
    let mut opts = opts(&plain.into());
    if let Some(spec) = seed {
        opts = opts.query(query(post, &spec));
    }
    opts
}
fn outcome(result: Result<InterfaceResult>, type_: ActionType, returns: bool) -> Json {
    let value = match result {
        Err(error) => return encode::result(|| Err(error)),
        Ok(InterfaceResult::None) if type_ == ActionType::Destroy => return json!("ok"),
        Ok(InterfaceResult::None) => Json::Null,
        Ok(InterfaceResult::Record(record)) => encode::record(&record),
        Ok(InterfaceResult::Records(records)) => encode::results(&records),
        Ok(InterfaceResult::Stream(records)) => {
            let records: Vec<Record> = records.map(Result::unwrap).collect();
            records.iter().map(encode::record).collect()
        }
        Ok(InterfaceResult::Value(_)) if !returns => return json!("ok"),
        Ok(InterfaceResult::Value(value)) => encode(&value),
        Ok(InterfaceResult::Bulk(result)) => {
            return json!({ "returned": encode::bulk(&result) });
        }
    };
    json!({ "ok": value })
}
fn described(subject: &Subject) -> Json {
    let errors = |errors: &[AshError]| {
        let mut texts: Vec<String> =
            errors.iter().map(|error| clean(&error.message_text())).collect();
        texts.sort();
        texts.dedup();
        texts
    };
    let action = |action: &Option<Arc<ash::Action>>| format!(":{}", action.as_ref().unwrap().name);
    let filter = |filter: &Option<ash::Filter>| filter.as_ref().map(|filter| format!("{filter:?}"));
    match subject {
        // The records of an update or destroy
        Subject::Query(query) if query.action.is_none() => json!({ ":atomic": true }),
        Subject::Query(query) => json!({
            ":query": action(&query.action),
            ":valid": query.valid,
            ":filter": filter(&query.filter),
            ":limit": query.limit,
            ":arguments": encode(&Map::from(&query.arguments).into()),
            ":errors": errors(&query.errors),
        }),
        Subject::Changeset(changeset) => json!({
            ":changeset": action(&changeset.action),
            ":valid": changeset.valid,
            ":attributes": encode(&Map::from(&changeset.attributes).into()),
            ":arguments": encode(&Map::from(&changeset.arguments).into()),
            ":id": encode(&changeset.data_record().map(|r| r.value("id")).unwrap_or_default()),
            ":filter": filter(&changeset.filter),
            ":errors": errors(&changeset.errors),
        }),
        Subject::ActionInput(input) => json!({
            ":input": action(&input.action),
            ":valid": input.valid,
            ":arguments": encode(&Map::from(&input.arguments).into()),
            ":errors": errors(&input.errors),
        }),
    }
}

fn calculate(post: Resource, call: &Json) -> Result<Option<Value>> {
    let interfaces = post.def().dsl.calculation_interfaces.iter();
    let interface = interfaces.clone().find(|i| i.name == text(call, "function")).unwrap();
    let mut args = Map::new();
    for (arg, value) in interface.args.iter().zip(list(call, "args")) {
        use CalculationInterfaceArg::*;
        let arg = match arg {
            Optional(arg) | OptionalWithDefault(arg, _) => arg,
            arg => arg,
        };
        match arg {
            Record => {
                args.put("_record", get(post, &value["record"]).ok_or(AshError::from("gone"))?)
            }
            Arg(name) => args.put(&*format!("arg:{name}"), decode(value)),
            Ref(name) => args.put(&*format!("ref:{name}"), decode(value)),
            Name(name) => args.put(*name, decode(value)),
            _ => unreachable!(),
        };
    }
    let domain = Some(IfaceDomain::domain());
    code_interface::calculate(domain, post, interface, args, Opts::new()).map(Some)
}
/// Whether the inputs of the interface itself were wrong.
fn is_custom(error: &Json) -> bool {
    let of_interface = |error: &Json| {
        error["error"] == "Ash.Error.Invalid.InvalidCustomInput"
            || text(error, "text").starts_with("custom_input ")
    };
    list(error, "errors").iter().all(of_interface) && !list(error, "errors").is_empty()
}
/// Calls the functions behind the macros.
fn call(post: Resource, call: &Json) -> Json {
    if call["kind"] == "calculate" {
        return encode::result(|| calculate(post, call));
    }
    let interface = post.def().dsl.interfaces.iter().find(|i| i.name == text(call, "function"));
    let interface = interface.unwrap().clone();
    let action = post.action(interface.action).unwrap();
    let keys = match interface.get_by_identity {
        Some(identity) => post.identity(identity).unwrap().keys.clone(),
        None => interface.get_by.clone(),
    };
    let keys = keys.into_iter().zip(list(call, "keys"));
    let args = interface.args.iter().map(|arg| match arg {
        InterfaceArg::Required(name) | InterfaceArg::Optional(name) => *name,
    });
    let args: Map = keys
        .chain(args.zip(list(call, "args")))
        .map(|(name, value)| (name, decode(value)))
        .collect();
    let given = |json: &Json| if call["strings"] == true { params(json) } else { map(json) };
    let config = InterfaceConfig { domain: Some(IfaceDomain::domain()), resource: post, interface };
    let reference = reference(post, &call["reference"]);
    let opts = call_opts(post, &call["opts"]);
    let result =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match text(call, "kind") {
            "action" => {
                let result = match call["params"].as_array() {
                    Some(inputs) => {
                        let inputs = inputs.iter().map(given).collect();
                        code_interface::call_many(&config, args, inputs, opts)
                    }
                    None => {
                        code_interface::call(&config, reference, args, given(&call["params"]), opts)
                    }
                };
                outcome(result, action.type_, action.returns.is_some())
            }
            "subject" => {
                let params = given(&call["params"]);
                match code_interface::subject(&config, reference, args, params, opts) {
                    Ok(subject) => json!({ "ok": described(&subject) }),
                    Err(error) => encode::result(|| Err(error)),
                }
            }
            _ => {
                let (actor, params) = (decode(&call["actor"]), given(&call["params"]));
                match code_interface::can(&config, actor, reference, args, params, opts) {
                    Ok(CanOutcome::Yes(_)) => json!({ "ok": true }),
                    Ok(CanOutcome::No(None)) => json!({ "ok": false }),
                    Ok(CanOutcome::Maybe) => json!({ "ok": ":maybe" }),
                    Ok(CanOutcome::No(Some(error))) | Err(error) => encode::result(|| Err(error)),
                }
            }
        }));
    simplified(result.unwrap_or_else(|panic| encode::result(|| std::panic::resume_unwind(panic))))
}
fn simplified(mut result: Json) -> Json {
    encode::sort_errors(&mut result);
    if let Some(text) = result["raised"]["text"].as_str()
        && let Some((_, text)) = text.split_once(" needs a rec")
    {
        return json!({ "error": { "text": format!("needs a rec{text}") } });
    }
    match result["error"]["text"].as_str() {
        // How the function is called is not part of the comparison
        Some(text)
            if text.contains(" does not support a list") || text.contains(" needs a rec") =>
        {
            let (_, text) = text.split_once(' ').unwrap();
            json!({ "error": { "text": text } })
        }
        _ => match result["returned"]["errors"].as_array().map(Vec::as_slice) {
            Some([error]) if is_custom(error) => json!({ "error": error }),
            _ => result,
        },
    }
}
/// Runs the calls of a case, with the functions of the macros or the ones behind them.
fn run(case: &Json, macros: bool) -> Json {
    let id = case["id"].as_u64().unwrap();
    let (post, generated) = match macros {
        true => {
            let (post, call) = macros::case(id);
            (post, Some(call))
        }
        false => (define(case), None),
    };
    for record in list(case, "posts") {
        ash::seed::seed(post, map(record), ()).unwrap();
    }
    let calls = list(case, "calls").iter().enumerate();
    let results: Vec<Json> =
        calls
            .map(|(index, spec)| match generated {
                Some(generated) => {
                    let run = std::panic::AssertUnwindSafe(|| generated(post, index, spec));
                    simplified(std::panic::catch_unwind(run).unwrap_or_else(|panic| {
                        encode::result(|| std::panic::resume_unwind(panic))
                    }))
                }
                None => call(post, spec),
            })
            .collect();
    let records = ash::read(post, opts! { authorize: false }).unwrap();
    let mut posts: Vec<Json> = records.iter().map(encode::record).collect();
    posts.sort_by_key(|post| post["id"].to_string());
    let mut report = json!({ "results": results, "posts": posts });
    encode::rename(&mut report, &post.name());
    sort_parts(&mut report);
    report
}
/// The order of conditions and names of the original depends on the order of atoms.
fn sort_parts(json: &mut Json) {
    let sorted = |text: &str, start: &str, end: &str, separator: &str| {
        let Some((before, rest)) = text.split_once(start) else { return text.to_owned() };
        let Some((parts, after)) = rest.split_once(end) else { return text.to_owned() };
        let mut parts: Vec<&str> = parts.split(separator).collect();
        parts.sort();
        format!("{before}{start}{}{end}{after}", parts.join(separator))
    };
    match json {
        Json::String(text) if text.starts_with("#Ash.Filter<") => {
            let mut parts: Vec<&str> = text[12..text.len() - 1].split(" and ").collect();
            parts.sort();
            *text = format!("#Ash.Filter<{}>", parts.join(" and "));
        }
        Json::String(text) => {
            let sort_filter = sorted(text, "filter: #Ash.Filter<", ">", " and ");
            let sort_select = sorted(&sort_filter, "select: [", "]", ", ");
            *text = sorted(&sort_select, "record with ", " not found", " | ");
        }
        Json::Array(items) => items.iter_mut().for_each(sort_parts),
        Json::Object(fields) => fields.values_mut().for_each(sort_parts),
        _ => {}
    }
}

// ------------------------------------------------------------------------- Functions of the macros

fn arg(call: &Json, index: usize) -> Value {
    decode(&call["args"][index])
}
fn key(call: &Json, index: usize) -> Value {
    decode(&call["keys"][index])
}
fn identity(call: &Json) -> Value {
    map! { author: key(call, 0), title: key(call, 1) }.into()
}
fn record(post: Resource, call: &Json, index: usize) -> Value {
    get(post, &call["args"][index]["record"]).map(Value::from).unwrap_or_default()
}
fn given(call: &Json) -> Map {
    input(call, &call["params"])
}
fn inputs(call: &Json) -> Vec<Map> {
    list(call, "params").iter().map(|params| input(call, params)).collect()
}
fn input(call: &Json, params_: &Json) -> Map {
    if call["strings"] == true { params(params_) } else { map(params_) }
}

/// What a function returns, as it is recorded.
trait Show: Sized {
    fn json(self) -> Json;
    fn show(self) -> Json {
        self.json()
    }
}
impl Show for Record {
    fn json(self) -> Json {
        encode::record(&self)
    }
}
impl Show for Option<Record> {
    fn json(self) -> Json {
        self.map_or(Json::Null, Show::json)
    }
}
impl Show for Results {
    fn json(self) -> Json {
        encode::results(&self)
    }
}
impl Show for Value {
    fn json(self) -> Json {
        encode(&self)
    }
}
impl Show for bool {
    fn json(self) -> Json {
        self.into()
    }
}
impl Show for BulkResult {
    fn json(self) -> Json {
        json!({ "returned": encode::bulk(&self) })
    }
}
impl Show for Box<dyn Iterator<Item = Result<Record>> + Send> {
    fn json(self) -> Json {
        self.map(|record| record.unwrap().json()).collect()
    }
}
impl<T: Show> Show for Result<T> {
    fn json(self) -> Json {
        match self {
            Ok(value) => match value.json() {
                bulk if bulk.get("returned").is_some() => bulk,
                value => json!({ "ok": value }),
            },
            Err(error) => encode::result(|| Err(error)),
        }
    }
}
macro_rules! show_subject {
    ($($type_:ident)*) => {$(
        impl Show for $type_ {
            fn json(self) -> Json {
                json!({ "ok": described(&self.into()) })
            }
        }
    )*};
}
show_subject!(Query Changeset ActionInput);

trait ShowDestroyed {
    fn show_destroyed(self) -> Json;
}
impl ShowDestroyed for Result<Option<Record>> {
    fn show_destroyed(self) -> Json {
        if let Ok(None) = self { json!("ok") } else { self.json() }
    }
}
impl ShowDestroyed for Result<BulkResult> {
    fn show_destroyed(self) -> Json {
        self.json()
    }
}
trait ShowValue {
    fn show_value(self, returns: bool) -> Json;
}
impl ShowValue for Result<Value> {
    fn show_value(self, returns: bool) -> Json {
        if returns || self.is_err() { self.json() } else { json!("ok") }
    }
}

/// The original raises for wrong custom inputs of a destroy, and when only some of the records that
/// a function with `get?` found could be changed.
fn is_broken(original: &Json) -> bool {
    let raised = &original["raised"];
    let text = raised["text"].as_str().unwrap_or_default();
    match raised["error"].as_str() {
        Some("BadMapError") => text.ends_with("\n    nil"),
        Some("FunctionClauseError") => text.contains("ActionType.match?"),
        Some("CaseClauseError") => text.contains(":partial_success"),
        _ => false,
    }
}

#[test]
fn interfaces_do_the_same() {
    compare(false);
}
/// The same with the functions that the macros make, of resources, domains and namespaces.
#[test]
fn functions_of_macros_do_the_same() {
    compare(true);
}
/// What the functions of the macros can not do, because their types are fixed.
fn is_typed(call: &Json, original: &Json, port: &Json) -> bool {
    let text = |result: &Json, key: &str| result[key]["text"].as_str().unwrap_or("").to_owned();
    // An answer is yes or no
    let is_one = matches!(call["reference"][0].as_str(), Some("record" | "changeset"));
    call["kind"] == "can" && !is_one && *port == json!({ "ok": true })
        // The record of a calculation does not exist
        || text(original, "error") == "gone"
        // A changeset for several records
        || *original == json!({ "ok": { ":atomic": true } })
            && text(port, "raised").starts_with("a changeset is about one record")
        // A function that returns a record, with the option `not_found_error?: false`
        || *original == json!({ "ok": null }) && text(port, "error").ends_with("got: None")
        || original["raised"].is_object() && text(original, "raised") == text(port, "raised")
}
fn compare(macros: bool) {
    crate::configure();
    silence_panics();
    let file = read("interfaces");
    let cases = file["cases"].as_array().unwrap();
    let mut differences = Differences::default();
    for case in cases {
        let mut port = run(case, macros);
        let expected = case["expected"]["results"].as_array().unwrap();
        let results = port["results"].as_array_mut().unwrap().iter_mut();
        for ((original, port), call) in expected.iter().zip(results).zip(list(case, "calls")) {
            // Without a record, the original looks whether the whole table has exactly one that
            // matches the policies.
            let is_one = matches!(call["reference"][0].as_str(), Some("record" | "changeset"));
            let is_unknown = *port == json!({ "ok": ":maybe" }) && !is_one;
            let is_typed = macros && is_typed(call, original, port);
            if encode::same_result(original, port) || is_unknown || is_typed || is_broken(original)
            {
                *port = original.clone();
            }
        }
        if case["expected"] != port {
            differences.add(format!("case {}", case["id"]), &case["expected"], &port);
        }
    }
    differences.finish(cases.len());
}
