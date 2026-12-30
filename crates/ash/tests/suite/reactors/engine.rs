//! The steps that are not specific to Ash, tracing, and notifications.

use super::*;
use crate::support::{see, seen};
use ash::reactor::{
    self, Arguments, AshStep, Compensation, Completion, ContextExt, Middleware, Outcome,
    ReactorModule, StepError, StepImpl, StepResult, TemplateExt, Undone,
};
use ash::tracer::TracerRef;
use ash::tracer::simple::{Simple, gather_spans};
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Args = Arguments<Value>;

reactor! {
    Greet;
    input :whom
    step :greet {
        argument :whom, input(:whom)
        run |arguments| Ok(format!("Hello, {}!", arguments["whom"]))
    }
}
reactor! {
    GreetWithAsh;
    input :title
    ash_step :greet {
        argument :title, input(:title)
        run |arguments, _context| Ok(format!("hello {}", arguments["title"]))
    }
}
#[test]
fn runs_functions() {
    assert_eq!(Greet::run(map! { whom: "Marty" }, ()).unwrap(), "Hello, Marty!".into());
    assert_eq!(GreetWithAsh::run(map! { title: "world" }, ()).unwrap(), "hello world".into());
    assert_error(Greet::run((), ()), "Reactor is missing the following inputs; `:whom`");
}

fn double(arguments: &Args, _: &reactor::Context) -> Result<Value> {
    Ok((arguments["n"].as_int().ok_or("expected a number")? * 2).into())
}
struct Add {
    n: i128,
}
impl StepImpl<Value> for Add {
    fn run(&self, arguments: &Args, _: &reactor::Context) -> Result<Outcome<Value>, StepError> {
        Ok(Outcome::done(arguments["n"].as_int().unwrap() + self.n))
    }
    fn can_undo(&self, _: &reactor::Step<Value>) -> bool {
        true
    }
    fn undo(&self, value: &Value, _: &Args, _: &reactor::Context) -> Result<Undone, StepError> {
        see(format!("undo add {value}"));
        Ok(Undone::Done)
    }
}
reactor! {
    Calculate, name: "Calculate";
    /// Counted from zero.
    input :numbers { transform |numbers| match numbers { Value::Nil => list![1, 2], numbers => numbers } }
    input :offset, default: 100, description: "Added at the end"
    step :first {
        description "Takes the second number"
        argument :n, input(:numbers, [1]) { transform |n| n.as_int().unwrap() + 1  description "x" }
        run double
        async? false
    }
    step :second, double { argument :n, result(:first) }
    step :third, (Add { n: 1 }) { argument :n, result(:second) }
    step :last {
        argument :n, result(:third)
        argument :offset, input(:offset)
        argument :constant, value(%{a: [b: 1000]})
        argument :nested, (reactor::result("third").map(Ok::<_, AshError>))
        transform |mut arguments| {
            let constant = arguments["constant"].field("a").field("b");
            arguments.insert("constant", constant);
            arguments
        }
        run |arguments| {
            let numbers = ["n", "offset", "constant"].map(|name| arguments[name].as_int().unwrap());
            assert_eq!(arguments["n"], arguments["nested"]);
            Ok(numbers.iter().sum::<i128>())
        }
    }
    return :last
    description "Calculates something"
}
#[test]
fn arguments_come_from_everywhere() {
    let result = Calculate::run(map! { numbers: list![5, 7] }, ()).unwrap();
    assert_eq!(result, ((7 + 1) * 4 + 1 + 100 + 1000).into());
    let result = Calculate::run(map! { numbers: Value::Nil, offset: 0 }, ()).unwrap();
    assert_eq!(result, ((2 + 1) * 4 + 1 + 1000).into());

    let reactor = Calculate::reactor();
    assert_eq!((Calculate::NAME, reactor.name().as_str()), ("Calculate", "Calculate"));
    assert_eq!(reactor.description(), Some("Calculates something"));
    assert_eq!(reactor.inputs()[0].description.as_deref(), Some("Counted from zero."));
    assert_eq!(reactor.steps()[0].description.as_deref(), Some("Takes the second number"));
    assert_eq!(reactor.steps()[0].arguments[0].description.as_deref(), Some("x"));
}

// ------------------------------------------------------------------------- Compensating, undoing

reactor! {
    Retry;
    input :tries
    step :first { run || Ok(1)  undo |value| { see(format!("undo {value}")); Ok(()) } }
    step :flaky {
        argument :tries, input(:tries)
        argument :first, result(:first)
        max_retries 2
        backoff |_error, _arguments, context| Some(Duration::from_millis(context.current_try as u64))
        run |arguments, context| {
            see(format!("try {}", context.current_try));
            if Value::from(context.current_try) < arguments["tries"] {
                return Err("not yet".into());
            }
            Ok("done")
        }
        compensate |error| {
            see(format!("compensate {}", error.get_message().unwrap_or_default()));
            Ok(Compensation::retry())
        }
        undo |value, arguments| {
            see(format!("undo {value} {}", arguments["first"]));
            Ok(Undone::Done)
        }
    }
    step :last {
        wait_for [:first, :flaky]
        argument :tries, input(:tries)
        run |arguments| match arguments["tries"].as_int() {
            Some(1) => Err("changed my mind".into()),
            _ => Ok(()),
        }
        compensate |_error| Ok(())
    }
    collect :result { argument :last, result(:last)  argument :flaky, result(:flaky) }
}
#[test]
fn steps_are_retried_compensated_and_undone() {
    let result = run!(Retry { tries: 0 }).unwrap();
    assert_eq!(result, map! { last: Value::Nil, flaky: "done" }.into());
    assert_eq!(seen(), ["try 0"]);

    assert_error(run!(Retry { tries: 1 }), "changed my mind");
    let first = ["try 0", "compensate not yet", "try 1"];
    assert_eq!(seen(), [&first[..], &["undo done 1", "undo 1"]].concat());

    let error = assert_error(run!(Retry { tries: 9 }), "not yet");
    assert!(error.to_string().contains("attempting to run the `:flaky` step"), "{error}");
    let retries = ["compensate not yet", "try 2", "compensate not yet", "undo 1"];
    assert_eq!(seen(), [&first[..], &retries].concat());
}

reactor! {
    GoOn;
    step :fails {
        run || Err::<(), _>(AshError::required("title", "attribute"))
        compensate |error| match error.has_kind(ErrorKind::Required) {
            true => Ok(Compensation::resume_with("no title")),
            false => Ok(Compensation::Fail),
        }
    }
}
struct Notifying;
impl AshStep for Notifying {
    fn run(&self, arguments: &Args, context: &reactor::Context) -> Result<StepResult> {
        let input = map! { title: arguments.value("title") };
        let opts = context.to_opts().return_notifications(true);
        let changeset = Changeset::for_create(ReactorsPost, "create", input, ());
        let (post, notifications) = ash::create_returning_notifications(changeset, opts)?;
        Ok(StepResult::from(Outcome::done(post)).with_notifications(notifications))
    }
    fn undo(&self, value: &Value, _: &Args, _: &reactor::Context) -> Result<Undone> {
        see(format!("undo {}", value.field("title")));
        Ok(Undone::Done)
    }
}
reactor! {
    Implemented;
    input :fail
    ash_step :post, Notifying { argument :title, value("Title") }
    step :nothing_sent { wait_for :post  run || { assert!(received().is_empty()); Ok(()) } }
    flunk :fail, value("hell") { wait_for :nothing_sent  argument :fail, input(:fail)
        where |arguments| arguments["arguments"].field("fail").is_truthy() }
}
#[test]
fn steps_can_be_implemented_by_types() {
    assert_eq!(GoOn::run((), ()).unwrap(), "no title".into());
    run!(Implemented { fail: false }).unwrap();
    assert_eq!(received().len(), 1);
    assert_error(run!(Implemented { fail: true }), "hell");
    assert!(received().is_empty());
    assert_eq!(seen(), ["undo Title"]);
}

// ---------------------------------------------------------------------- Steps with other steps

reactor! {
    Triple;
    input :n
    step :triple { argument :n, input(:n)  run |a| Ok(a["n"].as_int().unwrap() * 3)
        undo |value| { see(format!("undo {value}")); Ok(()) } }
}
reactor! {
    Nested;
    input :numbers
    input :fail { default false }
    map :triples {
        source input(:numbers)
        batch_size 2
        compose :triple, Triple { argument :n, element(:triples) }
        step :plus {
            argument :triple, result(:triple)
            argument :all, input(:numbers)
            run |a| Ok(a["triple"].as_int().unwrap() + a["all"].as_list().unwrap().len() as i128)
        }
        return :plus
    }
    switch :size {
        on result(:triples)
        matches? |triples| *triples == list![] {
            template :none {
                argument :numbers, input(:numbers)
                template "nothing in {numbers} {{}}"
            }
            return :none
        }
        matches? |triples| triples.as_list().unwrap()[0] > 10.into() { step :big { run || Ok("big") }  return :big }
        default {
            step :small { argument :t, result(:triples)  run |a| Ok(a["t"].clone()) }
            return :small
        }
    }
    group :grouped {
        argument :size, result(:size)
        before_all |arguments, context| {
            see(format!("before {}", arguments["size"]));
            Ok((arguments, context.with("factor", 10.into())))
        }
        step :factor { run |_, context| Ok(context.get("factor").unwrap().clone()) }
        step :other { run || Ok(2) }
        after_all |results| {
            let factor = |name: &str| results[name].as_int().unwrap();
            Ok(factor("factor") * factor("other"))
        }
    }
    around :wrapped, |arguments, _context, run| {
        see(format!("start {}", arguments["group"]));
        let results = run()?;
        see("end");
        Ok(results["inner"].clone())
    } {
        argument :group, result(:grouped)
        step :inner { argument :size, result(:size)  run |a| Ok(a["size"].clone())
            undo || { see("undo inner"); Ok(()) } }
    }
    step :last {
        argument :fail, input(:fail)
        argument :wrapped, result(:wrapped)
        run |arguments| match arguments["fail"].is_truthy() {
            true => Err("hell".into()),
            false => Ok(arguments["wrapped"].clone()),
        }
    }
}
#[test]
fn steps_can_contain_steps() {
    assert_eq!(run!(Nested { numbers: list![4, 5] }).unwrap(), "big".into());
    assert_eq!(seen(), ["before big", "start 20", "end"]);
    assert_eq!(run!(Nested { numbers: list![1, 2, 3] }).unwrap(), list![6, 9, 12]);
    assert_eq!(run!(Nested { numbers: list![] }).unwrap(), "nothing in [] {}".into());
    seen();
    assert_error(run!(Nested { numbers: list![4, 5, 6], fail: true }), "hell");
    let expected = ["before big", "start 20", "end", "undo inner", "undo 18", "undo 15", "undo 12"];
    assert_eq!(seen(), expected);
}

reactor! {
    ChoosesSteps;
    input :skip
    input :n
    group :grouped {
        argument :n, input(:n)
        argument :skip, input(:skip)
        before_all |mut arguments, context, mut steps| {
            let skip = arguments["skip"].to_string();
            steps.retain(|step| step.name != *skip.as_str());
            arguments.insert("n", 7.into());
            Ok((arguments, context, steps))
        }
        step :a { argument :n, input(:n)  run |a| Ok(a["n"].clone()) }
        step :b { argument :skip, input(:skip)  run |a| Ok(a["skip"].clone()) }
    }
    around :wrapped, |arguments, context, steps, run| {
        let mut inputs = arguments.clone();
        inputs.insert("n", 8.into());
        let results = run(inputs, context.clone().with("extra", 1.into()), steps)?;
        Ok(results["c"].clone())
    } {
        argument :n, input(:n)
        step :c {
            argument :n, input(:n)
            run |a, context| Ok(list![a["n"].clone(), context.get("extra").unwrap().clone()])
        }
    }
    map :each {
        source value([1, 2])
        argument :n, input(:n)
        step :pair { argument :item, element(:each)
            run |a| Ok(list![a["item"].clone(), a["n"].clone()]) }
        // An input that the map has as an argument
        compose :triple, Triple
        collect :both { argument :pair, result(:pair)  argument :triple, result(:triple) }
        return :both
    }
    collect :all {
        argument :grouped, result(:grouped)
        argument :wrapped, result(:wrapped)
        argument :first, result(:each, [0, :triple])
        argument :last, result(:each, [1, :pair])
    }
}
#[test]
fn functions_change_steps_and_inputs() {
    let expected = map! {
        grouped: map! { a: 7 }, wrapped: list![8, 1], first: 15, last: list![2, 5]
    };
    assert_eq!(run!(ChoosesSteps { skip: "b", n: 5 }).unwrap(), expected.into());
}

reactor! {
    Increment;
    input :n
    step :next { argument :n, input(:n)  run |a| Ok(a["n"].as_int().unwrap() + 1) }
    collect :result { argument :n, result(:next) }
}
reactor! {
    CountToTen;
    recurse :count, Increment {
        argument :n, value(0)
        exit_condition |result| result.field("n") == 10.into()
        max_iterations 100
    }
    debug :log { argument :count, result(:count)  level :info }
    return :count
}
reactor! {
    ContainsItself;
    compose :itself, AlsoContains
}
reactor! {
    AlsoContains;
    compose :other, ContainsItself
}
#[test]
fn reactors_can_be_reused() {
    assert_eq!(CountToTen::run((), ()).unwrap(), map! { n: 10 }.into());
    let error = assert_error(ContainsItself::run((), ()), "a reactor can not contain itself");
    assert!(error.to_string().contains("AlsoContains"), "{error}");
}

// ------------------------------------------------------------------ Halting, middleware, tracing

struct Counting;
impl Middleware<Value> for Counting {
    fn init(&self, context: reactor::Context) -> Result<reactor::Context, StepError> {
        let runs = context.get("runs").and_then(Value::as_int).unwrap_or(0);
        Ok(context.with("runs", (runs + 1).into()))
    }
}
reactor! {
    Halting;
    middlewares { middleware Counting }
    create :post, ReactorsPost { inputs title: value("Title") }
    step :halt { wait_for :post  run || Ok(Outcome::halt("halted")) }
    step :runs {
        argument :halted, result(:halt)
        run |arguments, context| {
            assert_eq!(arguments["halted"], "halted".into());
            Ok(context.get("runs").unwrap().clone())
        }
    }
}
#[test]
fn halted_reactors_go_on() {
    let mut execution = Halting::start((), ()).unwrap();
    assert_eq!(execution.run(&Options::sync()).unwrap(), Completion::Halted);
    assert!(received().is_empty());
    assert_eq!(execution.run(&Options::sync()).unwrap(), Completion::Complete(2.into()));
    assert_eq!(received().len(), 1);
    assert_error(Halting::run((), ()), "The reactor was halted by a step.");
}

struct Refuse;
impl Middleware<Value> for Refuse {
    fn complete(&self, _: Value, _: &reactor::Context) -> Result<Value, StepError> {
        Err("not today".into())
    }
}
reactor! {
    Refused;
    middlewares { middleware Refuse }
    create :post, ReactorsPost {
        inputs title: value("Title")
        undo :always
        undo_action :soft_delete
    }
}
#[test]
fn notifications_are_sent_after_all_middleware_agreed() {
    let mut execution = Refused::start((), ()).unwrap();
    let error = execution.run(&Options::sync()).unwrap_err();
    assert_eq!(error.to_string(), "not today");
    assert!(received().is_empty());
    // The steps are done, and stay so until somebody undoes them
    let deleted = || ReactorsPost::list((), ()).unwrap()[0]["deleted"].clone();
    assert_ne!(deleted(), true.into());
    execution.undo().unwrap();
    assert_eq!(deleted(), true.into());
}

reactor! {
    Observed;
    middlewares { middleware reactor::Telemetry }
    input :who
    step :first {
        argument :who, input(:who)
        run |arguments| Ok(format!("{}!", arguments["who"]))
        undo || Ok(())
    }
    step :second {
        argument :first, result(:first)
        where || true
        run |_arguments, context| match context.current_try {
            0 => Err("not yet".into()),
            _ => Ok(1),
        }
        compensate || Ok(Compensation::retry())
        max_retries 2
    }
    step :third {
        argument :second, result(:second)
        argument :who, input(:who)
        run |arguments| if arguments["who"] == "bad".into() { Err("no".into()) } else { Ok(2) }
    }
}
/// The events of a run: what, which step, the status, and the arguments or result.
fn events(who: &str) -> Vec<String> {
    let events = Arc::new(Mutex::new(vec![]));
    let (seen, thread) = (events.clone(), std::thread::current().id());
    let id = format!("events of {who}");
    ash::tracer::telemetry::attach(
        &id,
        &["reactor"],
        true,
        move |event, measurements, metadata| {
            if std::thread::current().id() != thread || metadata.get_name("of") != Some(&1.into()) {
                return;
            }
            assert_eq!(measurements.has_name("duration"), event.last().unwrap() == "stop");
            let text = |name: &str| match metadata.get_name(name) {
                Some(Value::Opaque(error)) => error.downcast_ref::<AshError>().unwrap().to_string(),
                value => value.cloned().unwrap_or_default().to_string(),
            };
            let more = ["step", "status", "arguments", "result"].map(text).join(" ");
            seen.lock().unwrap().push(format!("{} {more}", event[1..].join(".")).trim_end().into());
        },
    );
    let context = map! { telemetry_metadata: map! { of: 1 } };
    let result =
        Observed::run_with(map! { who: who }, opts! { context: context }, &Options::sync());
    assert_eq!(result.is_ok(), who != "bad");
    ash::tracer::telemetry::detach(&id);
    Arc::try_unwrap(events).map(|events| events.into_inner().unwrap()).unwrap_or_default()
}
#[test]
fn reactors_send_telemetry_events() {
    let until_third = |who: &str| {
        [
            "run.start".to_owned(),
            format!("step.run.start :first  %{{who: \"{who}\"}}"),
            format!("step.run.stop :first ok  {who}!"),
            format!("step.guard.start :second  %{{first: \"{who}!\"}}"),
            "step.guard.stop :second ok".into(),
            format!("step.run.start :second  %{{first: \"{who}!\"}}"),
            "step.run.stop :second error  not yet".into(),
            "step.compensate.start :second   not yet".into(),
            "step.compensate.stop :second retry".into(),
            format!("step.guard.start :second  %{{first: \"{who}!\"}}"),
            "step.guard.stop :second ok".into(),
            format!("step.run.start :second  %{{first: \"{who}!\"}}"),
            "step.run.stop :second ok  1".into(),
            format!("step.run.start :third  %{{second: 1, who: \"{who}\"}}"),
        ]
    };
    let good = events("me");
    assert_eq!(good[..14], until_third("me"));
    assert_eq!(good[14..], ["step.run.stop :third ok  2", "run.stop  ok  2"]);
    let bad = events("bad");
    assert_eq!(bad[..14], until_third("bad"));
    let end = [
        "step.run.stop :third error  no",
        "step.undo.start :first",
        "step.undo.stop :first ok",
        "run.stop  error",
    ];
    assert_eq!(bad[14..], end);
}

reactor! {
    Trace;
    create :create_post, ReactorsPost, :create { inputs %{title: value("A wonderful post")} }
    read_one :reload_post, ReactorsPost, :with_title {
        inputs %{title: result(:create_post, [:title])}
    }
    update :update_post, ReactorsPost, :update {
        initial result(:reload_post)
        inputs %{title: value("Another wonderful post")}
    }
    destroy :destroy_post, ReactorsPost, :destroy { initial result(:update_post) }
}
#[test]
fn actions_are_traced_in_all_threads() {
    for options in [Options::sync(), Options::new()] {
        let opts = opts! { tracer: TracerRef::new(Simple) };
        assert_eq!(Trace::run_with((), opts, &options).unwrap(), Value::atom("ok"));
        let names: Vec<String> = gather_spans().into_iter().map(|span| span.name).collect();
        let expected = [
            "changeset:reactors_post:create",
            "reactors_domain:reactors_post.create",
            "query:reactors_post:with_title",
            "reactors_domain:reactors_post.with_title",
            "changeset:reactors_post:update",
            "reactors_domain:reactors_post.update",
            "changeset:reactors_post:destroy",
            "reactors_domain:reactors_post.destroy",
        ];
        let actions: Vec<&String> =
            names.iter().filter(|name| expected.contains(&name.as_str())).collect();
        assert_eq!(actions, expected, "{names:?}");
    }
}
