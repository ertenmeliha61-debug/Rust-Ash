//! Random reactors: the log of all callbacks and events, results and errors.

use super::{Differences, clean, read, silence_panics, value_of};
use ash::Value;
use ash::prelude::*;
use ash::reactor::{
    Argument, Arguments, Around, Compensation, Completion, Compose, Context, Event, Execution,
    Failure, ForEach, Group, Guard, GuardResult, Input, IntoSteps, MermaidOptions, Middleware,
    Nested, Options, Outcome, Reactor, ReactorError, Recurse, Step, StepError, Switch, Template,
    Undone, collect, element, flunk, input, result,
};
use serde_json::{Value as Json, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Args = Arguments<Value>;
type R<T> = Result<T, StepError>;

// ----------------------------------------------------------------------------------------- State

/// What the functions of a reactor do, and what they were called with.
struct State {
    script: Json,
    counts: Mutex<HashMap<String, usize>>,
    log: Mutex<Vec<Json>>,
}
/// The elements of a tuple as it is printed: `{Reactor.Step.Map, :m, {:compose, :a}, 0}`.
fn parts(name: &str) -> Vec<&str> {
    let Some(inner) = name.strip_prefix('{').and_then(|name| name.strip_suffix('}')) else {
        return vec![];
    };
    let (mut parts, mut depth, mut start) = (vec![], 0, 0);
    for (index, char) in inner.char_indices() {
        match char {
            '{' => depth += 1,
            '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(inner[start..index].trim());
                start = index + 1;
            }
            _ => {}
        }
    }
    parts.push(inner[start..].trim());
    parts
}
fn base(name: &str) -> &str {
    match parts(name).as_slice() {
        ["Reactor.Step.Map", _, step, _] => base(step),
        [":compose", step] => base(step),
        _ => name.trim_start_matches(':'),
    }
}
fn index(name: &str) -> usize {
    match parts(name).as_slice() {
        ["Reactor.Step.Map", _, _, index] => index.parse().unwrap(),
        _ => 0,
    }
}
impl State {
    fn log(&self, entry: Json) {
        self.log.lock().unwrap().push(entry);
    }
    fn take_log(&self) -> Json {
        std::mem::take(&mut *self.log.lock().unwrap()).into()
    }
    /// What this call of a function of a step does.
    fn behaviour(&self, callback: &str, name: &str) -> Vec<Json> {
        let mut counts = self.counts.lock().unwrap();
        let count = counts.entry(format!("{callback} {name}")).or_default();
        let position = *count + index(name);
        *count += 1;
        let outcomes = self.script[base(name)][callback].as_array().cloned().unwrap_or_default();
        let outcome = outcomes.get(position).or(outcomes.last());
        outcome.and_then(Json::as_array).cloned().unwrap_or(vec![json!("ok"), json!(1)])
    }
    fn outcome(self: &Arc<Self>, behaviour: &[Json], arguments: &Value) -> R<Outcome<Value>> {
        let number = || Value::from(behaviour[1].as_i64().unwrap() + sum(arguments));
        let reason = || behaviour[1].as_str().unwrap().to_owned();
        Ok(match behaviour[0].as_str().unwrap() {
            "ok" => Outcome::done(number()),
            "map" => Outcome::done(Value::from(map! { n: number() })),
            "steps" => {
                let steps = behaviour[3].as_array().unwrap();
                Outcome::done(number()).with_steps(steps.iter().map(|s| step(self, s)).collect())
            }
            "error" => return Err(reason().into()),
            "raise" => panic!("{}", reason()),
            "retry" if behaviour[1].is_null() => Outcome::retry(),
            "retry" => Outcome::retry_because(reason()),
            "halt" => Outcome::halt(Value::from(behaviour[1].as_i64().unwrap())),
            other => panic!("unknown behaviour {other}"),
        })
    }
}
fn sum(value: &Value) -> i64 {
    match value {
        Value::Int(n) => *n as i64,
        Value::List(items) => items.iter().map(sum).sum(),
        Value::Map(map) => map.iter().map(|(_, value)| sum(value)).sum(),
        _ => 0,
    }
}

// --------------------------------------------------------------------------------------- Reports

fn to_json(value: &Value) -> Json {
    match value {
        Value::Nil => Json::Null,
        Value::Int(n) => json!(*n as i64),
        Value::Bool(value) => json!(value),
        Value::Str(text) => json!(&**text),
        Value::List(items) => items.iter().map(to_json).collect(),
        Value::Map(map) => {
            Json::Object(map.iter().map(|(key, value)| (key.to_string(), to_json(value))).collect())
        }
        _ => json!("..."),
    }
}
fn arguments_json(arguments: &Args) -> Json {
    to_json(&arguments.to_value())
}
fn text(error: &StepError) -> Json {
    json!(clean(&error.to_string()))
}
fn report(error: &ReactorError) -> Json {
    if let [Failure::Middleware(error)] = error.failures.as_slice() {
        return json!({ "raw": text(error) });
    }
    let failure = |failure: &Failure| {
        // Such an error does not know the step
        let step = failure
            .step()
            .filter(|_| !matches!(failure, Failure::Guard { .. } | Failure::GaveUp { .. }));
        json!({
            "error": failure.name(),
            "step": step.map(|name| name.inspect()),
            "text": clean(&failure.to_string()),
        })
    };
    let class = match error.class() {
        ash::reactor::FailureClass::Reactor => "Internal".into(),
        class => format!("{class:?}"),
    };
    json!({ "class": class, "errors": error.failures.iter().map(failure).collect::<Vec<_>>() })
}

struct Watch {
    name: &'static str,
    state: Arc<State>,
}
impl Watch {
    fn says(&self, callback: &str) -> R<()> {
        self.state.log(json!([callback, self.name]));
        let behaviour = self.state.behaviour(callback, self.name);
        match behaviour[0].as_str().unwrap() {
            "ok" => Ok(()),
            _ => Err(behaviour[1].as_str().unwrap().into()),
        }
    }
}
impl Middleware<Value> for Watch {
    fn init(&self, context: Context) -> R<Context> {
        self.says("init").map(|()| context)
    }
    fn halt(&self, context: Context) -> R<Context> {
        self.says("halt").map(|()| context)
    }
    fn complete(&self, result: Value, _: &Context) -> R<Value> {
        self.says("complete").map(|()| list![result, 1])
    }
    fn error(&self, _: &ReactorError, _: &Context) -> Option<ReactorError> {
        self.says("error").err().map(|error| Failure::Middleware(error).into())
    }
    fn event(&self, event: &Event<'_, Value>, step: &Step<Value>, _: &Context) {
        if self.name != "first" {
            return;
        }
        let kind = step.implementation.describe();
        let is_internal = ["Map", "Compose", "Switch", "Recurse", "ReturnArgument", "Fail"]
            .iter()
            .any(|name| kind == format!("Reactor.Step.{name}"));
        let reason = |reason: Option<&StepError>| match reason {
            Some(reason) => ("retry", text(reason)),
            None => ("retry", Json::Null),
        };
        let (prefix, (event, payload)) = match event {
            Event::ThreadStart | Event::ThreadStop => return,
            Event::GuardStart { arguments } => ("", ("guard_start", arguments_json(arguments))),
            Event::GuardPass => ("", ("guard_pass", Json::Null)),
            Event::GuardFail { result } => ("", ("guard_fail", guard_result(*result))),
            Event::RunStart { arguments } => ("run_", ("start", arguments_json(arguments))),
            Event::RunComplete { value } => ("run_", ("complete", to_json(value))),
            Event::RunError { error } => ("run_", ("error", text(error))),
            Event::RunHalt { value } => ("run_", ("halt", value.map(to_json).unwrap_or_default())),
            Event::RunRetry { reason: why } => ("run_", reason(*why)),
            Event::CompensateStart { reason } => ("compensate_", ("start", text(reason))),
            Event::CompensateComplete => ("compensate_", ("complete", Json::Null)),
            Event::CompensateContinue { value } => ("compensate_", ("continue", to_json(value))),
            Event::CompensateRetry { reason: why } => ("compensate_", reason(*why)),
            Event::CompensateError { error } => ("compensate_", ("error", text(error))),
            Event::UndoStart { .. } => ("undo_", ("start", Json::Null)),
            Event::UndoComplete => ("undo_", ("complete", Json::Null)),
            Event::UndoRetry { reason: why } => ("undo_", reason(*why)),
            Event::UndoError { error } => {
                ("undo_", ("error", error.map(text).unwrap_or(json!("..."))))
            }
            _ => panic!("unknown event"),
        };
        let payload = if is_internal { Json::Null } else { payload };
        let event = format!("{prefix}{event}");
        self.state.log(json!(["event", self.name, event, step.name.inspect(), payload]));
    }
}
fn guard_result(result: GuardResult<'_, Value>) -> Json {
    match result {
        Ok(Outcome::Done { value, .. }) => json!(["ok", to_json(value)]),
        Ok(Outcome::Halt(value)) => json!(["halt", value.to_string()]),
        Ok(Outcome::Retry(reason)) => json!(["retry", reason.as_ref().map(text)]),
        Ok(_) => json!("..."),
        Err(error) => json!(["error", text(error)]),
    }
}

// -------------------------------------------------------------------------------------- Building

fn name(spec: &Json) -> &str {
    spec["name"].as_str().unwrap()
}
fn list_of<'a>(spec: &'a Json, key: &str) -> &'a [Json] {
    spec[key].as_array().map(Vec::as_slice).unwrap_or_default()
}
fn is_true(spec: &Json, key: &str) -> bool {
    spec[key].as_bool() == Some(true)
}
fn template(spec: &Json) -> Template {
    let source = spec[1].as_str();
    let template = match spec[0].as_str().unwrap() {
        "input" => input(source.unwrap()),
        "result" => result(source.unwrap()),
        "element" => element(source.unwrap()),
        _ => return Template::from(value_of(&spec[1])),
    };
    let path = spec.as_array().unwrap()[2..].iter();
    path.fold(template, |template, key| template.at(key.as_str().unwrap()))
}
/// A function that changes a value.
fn transform(state: &Arc<State>, key: &str) -> impl Fn(Value) -> R<Value> + use<> {
    let (state, key) = (state.clone(), key.to_owned());
    move |value| {
        state.log(json!(["transform", key, to_json(&value)]));
        let behaviour = state.behaviour("transform", &key);
        Ok(match behaviour[0].as_str().unwrap() {
            "ok" => {
                let n = Value::from(behaviour[1].as_i64().unwrap());
                match value {
                    Value::Map(map) => {
                        Arc::unwrap_or_clone(map).with(Atom::new("zchanged"), n).into()
                    }
                    value => list![value, n],
                }
            }
            "raise" => panic!("{}", behaviour[1].as_str().unwrap()),
            _ => value,
        })
    }
}
fn arguments(state: &Arc<State>, spec: &Json) -> Vec<Argument<Value>> {
    let argument = |spec: &Json| {
        let argument = Argument::new(name(spec), template(&spec["source"]));
        match spec["transform"].as_str() {
            Some(key) => argument.transform(transform(state, key)),
            None => argument,
        }
    };
    list_of(spec, "args").iter().map(argument).collect()
}
/// What all steps have in common.
fn configure(state: &Arc<State>, spec: &Json, mut step: Step<Value>) -> Step<Value> {
    step.arguments.extend(arguments(state, spec));
    for name in list_of(spec, "wait_for") {
        step = step.wait_for(name.as_str().unwrap());
    }
    for (number, kind) in list_of(spec, "guards").iter().enumerate() {
        let (state, is_guard) = (state.clone(), kind == "guard");
        step = step.guard(move |arguments, context| {
            let step = context.current_step.as_ref().unwrap();
            let kind = if is_guard { "guard" } else { "where" };
            state.log(json!([kind, number, step.inspect(), arguments_json(arguments)]));
            let behaviour = state.behaviour(&format!("guard{number}"), step.as_str());
            match behaviour[0].as_str().unwrap() {
                "ok" => Guard::Continue,
                _ if !is_guard => Guard::Skip(Ok(Value::Nil)),
                "raise" => panic!("{}", behaviour[1].as_str().unwrap()),
                _ => {
                    let outcome = behaviour[1].as_array().unwrap();
                    match state.outcome(outcome, &arguments.to_value()) {
                        Ok(outcome) => Guard::Become(outcome),
                        Err(error) => Guard::Skip(Err(error)),
                    }
                }
            }
        });
    }
    if let Some(key) = spec["transform"].as_str() {
        let transform = transform(state, key);
        step = step.transform(move |arguments| {
            let changed = transform(arguments.to_value())?;
            Ok::<_, StepError>(ash::reactor::arguments_from(changed.as_map().unwrap().clone()))
        });
    }
    step
}
fn step(state: &Arc<State>, spec: &Json) -> Step<Value> {
    let own = state.clone();
    let mut step = Step::new(name(spec), move |arguments, context| {
        let name = context.current_step.as_ref().unwrap();
        own.log(json!([
            "run",
            name.inspect(),
            arguments_json(arguments),
            context.current_try,
            context.retries_remaining
        ]));
        own.outcome(&own.behaviour("run", name.as_str()), &arguments.to_value())
    });
    if is_true(spec, "compensate") {
        let own = state.clone();
        step = step.compensate(move |error, arguments, context| {
            let name = context.current_step.as_ref().unwrap();
            own.log(json!(["compensate", name.inspect(), text(error), arguments_json(arguments)]));
            let behaviour = own.behaviour("compensate", name.as_str());
            let reason = behaviour[1].as_str().unwrap_or_default().to_owned();
            Ok(match behaviour[0].as_str().unwrap() {
                "ok" => Compensation::Fail,
                "continue" => Compensation::Continue(behaviour[1].as_i64().unwrap().into()),
                "retry" if behaviour[1].is_null() => Compensation::retry(),
                "retry" => Compensation::retry_because(reason),
                "error" => return Err(StepError::from(reason)),
                _ => panic!("{reason}"),
            })
        });
    }
    if is_true(spec, "undo") {
        let own = state.clone();
        step = step.undo(move |value, arguments, context| {
            let name = context.current_step.as_ref().unwrap();
            own.log(json!([
                "undo",
                name.inspect(),
                to_json(value),
                arguments_json(arguments),
                context.current_try
            ]));
            let behaviour = own.behaviour("undo", name.as_str());
            let reason = behaviour[1].as_str().map(StepError::from);
            Ok(match behaviour[0].as_str().unwrap() {
                "ok" => Undone::Done,
                "retry" => Undone::Retry(reason),
                _ => return Err(reason.unwrap()),
            })
        });
    }
    if is_true(spec, "backoff") {
        let own = state.clone();
        step = step.backoff(move |error, arguments, context| {
            let name = context.current_step.as_ref().unwrap().inspect();
            own.log(json!(["backoff", name, error.map(text), arguments_json(arguments)]));
            Some(Duration::from_millis(1))
        });
    }
    step.max_retries = spec["max_retries"].as_u64().map(|max| max as usize);
    configure(state, spec, step.run_async(is_true(spec, "async")))
}
fn nested(state: &Arc<State>, pool: &[Json], spec: &Json) -> Nested {
    let mut nested = list_of(spec, "steps")
        .iter()
        .fold(Nested::new(), |nested, spec| nested.step(any_step(state, pool, spec)));
    if let Some(returns) = spec["return"].as_str() {
        nested = nested.returns(returns);
    }
    nested
}
fn any_step(state: &Arc<State>, pool: &[Json], spec: &Json) -> Vec<Step<Value>> {
    let (kind, step_name) = (spec["kind"].as_str().unwrap(), name(spec).to_owned());
    let (own, allow_async) = (state.clone(), is_true(spec, "allow_async"));
    let configured = |step| configure(state, spec, step);
    let inner = || {
        let inner = pool.iter().find(|reactor| reactor["name"] == spec["reactor"]).unwrap();
        reactor(state, pool, inner).unwrap()
    };
    let steps = match kind {
        "step" => step(state, spec).into_steps(),
        "collect" => configured(collect(step_name)).into_steps(),
        "flunk" => flunk::<Value>(step_name, spec["message"].as_str().unwrap())
            .configure(configured)
            .into_steps(),
        "compose" => Compose::new(step_name, inner())
            .support_undo(is_true(spec, "support_undo"))
            .allow_async(allow_async)
            .configure(|step| configured(step).run_async(is_true(spec, "async")))
            .into_steps(),
        "recurse" => {
            let max = spec["max_iterations"].as_u64().unwrap() as usize;
            let mut recurse = Recurse::new(&*step_name, inner()).max_iterations(max);
            if is_true(spec, "exit") {
                recurse = recurse.exit_when(move |result| {
                    own.log(json!(["exit", step_name, to_json(result)]));
                    own.behaviour("exit", &step_name)[0] == "ok"
                });
            }
            recurse.configure(configured).into_steps()
        }
        "map" => {
            let mut map = ForEach::new(step_name, template(&spec["source"]))
                .batch_size(spec["batch_size"].as_u64().unwrap() as usize)
                .allow_async(allow_async)
                .returns(spec["return"].as_str().unwrap());
            for spec in list_of(spec, "steps") {
                map = map.step(any_step(state, pool, spec));
            }
            map.configure(configured).into_steps()
        }
        "switch" => {
            let mut switch =
                Switch::new(&*step_name, template(&spec["on"])).allow_async(allow_async);
            for branch in list_of(spec, "matches") {
                let (own, name) = (own.clone(), step_name.clone());
                let limit = branch["limit"].as_i64().unwrap();
                let matches = move |value: &Value| {
                    own.log(json!(["matches", name, limit, to_json(value)]));
                    sum(value) > limit
                };
                switch = switch.matches(matches, nested(state, pool, branch));
            }
            if spec["default"].is_object() {
                switch = switch.default(nested(state, pool, &spec["default"]));
            }
            switch.configure(configured).into_steps()
        }
        "group" => {
            let (before, name) = (own.clone(), step_name.clone());
            let mut group = Group::new(step_name)
                .allow_async(allow_async)
                .before_all(move |arguments, context: Context| {
                    let name = context.current_step.clone().unwrap();
                    before.log(json!(["before_all", name.inspect(), arguments_json(&arguments)]));
                    let behaviour = before.behaviour("before", name.as_str());
                    before.outcome(&behaviour, &Value::Nil).map(|_| (arguments, context))
                })
                .after_all(move |results| {
                    own.log(json!(["after_all", name, arguments_json(&results)]));
                    own.outcome(&own.behaviour("after", &name), &results.to_value())
                });
            for spec in list_of(spec, "steps") {
                group = group.step(any_step(state, pool, spec));
            }
            group.configure(configured).into_steps()
        }
        "around" => {
            let mut around = Around::new(step_name, move |arguments, context, run| {
                let name = context.current_step.as_ref().unwrap();
                own.log(json!(["around", name.inspect(), arguments_json(arguments)]));
                let results = run()?;
                own.log(json!(["around_done", name.inspect(), arguments_json(&results)]));
                own.outcome(&own.behaviour("after", name.as_str()), &results.to_value())
            })
            .allow_async(allow_async);
            for spec in list_of(spec, "steps") {
                around = around.step(any_step(state, pool, spec));
            }
            around.configure(configured).into_steps()
        }
        other => panic!("unknown step {other}"),
    };
    steps.unwrap()
}
fn reactor(state: &Arc<State>, pool: &[Json], spec: &Json) -> Result<Reactor, ReactorError> {
    let mut builder = Reactor::builder(spec["name"].as_str().unwrap_or("main"));
    for spec in list_of(spec, "inputs") {
        let input = Input::new(name(spec));
        builder = builder.input(match spec["transform"].as_str() {
            Some(key) => input.transform(transform(state, key)),
            None => input,
        });
    }
    for spec in list_of(spec, "steps") {
        builder = builder.step(any_step(state, pool, spec));
    }
    for name in list_of(spec, "middleware") {
        let name = if name == "first" { "first" } else { "second" };
        builder = builder.middleware(Watch { name, state: state.clone() });
    }
    builder.returns(spec["return"].as_str().unwrap()).build()
}

// --------------------------------------------------------------------------------------- Running

fn run(pool: &[Json], case: &Json) -> Json {
    let state = Arc::new(State {
        script: case["script"].clone(),
        counts: Mutex::default(),
        log: Mutex::default(),
    });
    let reactor = match reactor(&state, pool, &case["reactor"]) {
        Ok(reactor) => reactor,
        Err(error) => return json!([{ "invalid": report(&error) }]),
    };
    let mut options = if is_true(case, "async") { Options::new() } else { Options::sync() };
    options.max_iterations = case["max_iterations"].as_u64().map(|max| max as usize);
    let inputs = ash::reactor::arguments_from(value_of(&case["inputs"]).as_map().unwrap().clone());
    let mut execution: Execution<Value> = reactor.start(inputs, ()).unwrap();
    let mut done = vec![];
    for _ in 0..=case["resume"].as_u64().unwrap() {
        let result = execution.run(&options);
        let log = state.take_log();
        match result {
            Ok(Completion::Halted) => done.push(json!({ "log": log, "halted": true })),
            Err(error) => {
                done.push(json!({ "log": log, "error": report(&error) }));
                break;
            }
            Ok(Completion::Complete(value)) => {
                done.push(json!({ "log": log, "ok": to_json(&value) }));
                if is_true(case, "undo") {
                    let result = execution.undo();
                    let log = state.take_log();
                    done.push(match result {
                        Ok(()) => json!({ "log": log, "ok": "undone" }),
                        Err(error) => json!({ "log": log, "error": report(&error) }),
                    });
                }
                break;
            }
        }
    }
    done.into()
}
/// The order in which things happen at the same time is not the same in every run. Which steps run
/// before one of them fails or halts neither.
fn without_order(results: &Json) -> Json {
    let results = results.as_array().unwrap();
    if results[0].get("ok").is_none() {
        return json!("it did not work");
    }
    let sorted = |result: &Json| {
        let mut result = result.clone();
        if let Some(error) = result.get_mut("error") {
            // The steps of composed reactors are undone in different orders, too
            *error = error["errors"].as_array().unwrap().len().into();
        }
        if let Some(log) = result["log"].as_array_mut() {
            log.sort_by_key(Json::to_string);
        }
        result
    };
    results.iter().map(sorted).collect()
}

/// Which argument of a step inside of a map is reported, when several have no value.
fn without_arguments(results: &Json) -> String {
    let pattern = regex::Regex::new(
        r"(\{Reactor.Step.Map, [^`]*` is expecting the value for argument )`[^`]*`.*?however [^.]*",
    );
    pattern.unwrap().replace_all(&results.to_string(), "$1").into_owned()
}

#[test]
fn reactors_do_the_same() {
    silence_panics();
    let file = read("engine");
    let pool = file["reactors"].as_array().unwrap();
    let cases = file["cases"].as_array().unwrap();
    let mut differences = Differences::default();
    for case in cases {
        let (mut original, mut port) = (case["expected"].clone(), run(pool, case));
        if is_true(case, "async") {
            (original, port) = (without_order(&original), without_order(&port));
        }
        if original != port && without_arguments(&original) != without_arguments(&port) {
            differences.add(format!("case {}", case["id"]), &original, &port);
        }
    }
    differences.finish(cases.len());
}

/// The lines of a diagram, with the text of nodes in place of their ids, which are hashes.
fn readable(lines: Vec<String>) -> Vec<String> {
    let id =
        regex::Regex::new(r"\b(input|step|return|reactor|value)_[0-9]+(_branch_[0-9]+)?").unwrap();
    let mut labels: HashMap<String, String> = HashMap::new();
    for line in &lines {
        let line = line.strip_prefix("subgraph ").unwrap_or(line);
        if let Some(found) = id.find(line).filter(|found| found.start() == 0)
            && line[found.end()..].starts_with(['[', '>', '{'])
        {
            labels.insert(found.as_str().into(), line[found.end()..].into());
        }
    }
    let readable = |line: &String| {
        let label = |found: &regex::Captures<'_>| match labels.get(&found[0]) {
            Some(label) => format!("({label})"),
            None => "(unknown)".into(),
        };
        id.replace_all(line, label).into_owned()
    };
    let mut lines: Vec<String> = lines.iter().map(readable).collect();
    lines.sort();
    lines
}
#[test]
fn diagrams_are_the_same() {
    let file = read("engine");
    let pool = file["reactors"].as_array().unwrap();
    let mut differences = Differences::default();
    let mut compared = 0;
    for case in file["cases"].as_array().unwrap() {
        let Some(original) = case["diagram"].as_array() else { continue };
        let state =
            Arc::new(State { script: Json::Null, counts: Mutex::default(), log: Mutex::default() });
        let options = MermaidOptions { expand: true, ..Default::default() };
        let port = reactor(&state, pool, &case["reactor"]).unwrap().to_mermaid(options);
        let original = original.iter().map(|line| line.as_str().unwrap().to_owned()).collect();
        let mut original = readable(original);
        let mut port = readable(port.lines().map(|line| line.trim().to_owned()).collect());
        // The original does not know where the inputs of a surrounding reactor are
        while let Some(at) = original.iter().position(|line| line.starts_with("(unknown)")) {
            let line = original.remove(at);
            let end = line.trim_start_matches("(unknown)");
            let same = port.iter().position(|line| line.ends_with(end) && !original.contains(line));
            port.remove(same.or_else(|| port.iter().position(|l| l.ends_with(end))).unwrap());
        }
        compared += 1;
        if original != port {
            differences.add(format!("case {}", case["id"]), &json!(original), &json!(port));
        }
    }
    differences.finish(compared);
}
