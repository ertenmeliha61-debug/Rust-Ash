use log::Log;
use reactor::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::time::Duration;

/// A list of things that happened.
mod log {
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    pub struct Log(Arc<Mutex<Vec<String>>>);
    impl Log {
        pub fn push(&self, entry: impl Into<String>) {
            self.0.lock().unwrap().push(entry.into());
        }
        pub fn entries(&self) -> Vec<String> {
            self.0.lock().unwrap().clone()
        }
    }
}

type R<T = AnyValue> = Result<T, StepError>;

fn any<T: std::any::Any + Send + Sync + std::fmt::Debug>(value: T) -> AnyValue {
    AnyValue::new(value)
}
fn int(value: &AnyValue) -> i64 {
    value.get_as()
}
fn ints(value: &AnyValue) -> Vec<i64> {
    value.items().unwrap().iter().map(int).collect()
}
fn list(values: &[i64]) -> AnyValue {
    AnyValue::from_items(values.iter().map(|n| any(*n)).collect())
}
/// Adds its arguments.
fn sum(name: &str) -> Step<AnyValue> {
    Step::new(name, |arguments, _| R::Ok(any(arguments.iter().map(|(_, v)| int(v)).sum::<i64>())))
}
fn constant(name: &str, value: i64) -> Step<AnyValue> {
    Step::new(name, move |_, _| R::Ok(any(value)))
}
fn failing(name: &str) -> Step<AnyValue> {
    Step::new(name, |_, _| -> Result<AnyValue, &str> { Err("oh no") })
}
/// A step that logs when it runs and when it is undone.
fn logged(log: &Log, name: &str) -> Step<AnyValue> {
    let (run, undo) = (log.clone(), log.clone());
    let (run_name, undo_name) = (name.to_owned(), name.to_owned());
    Step::new(name, move |_, _| {
        run.push(run_name.clone());
        R::Ok(any(1i64))
    })
    .undo(move |_, _, _| {
        undo.push(format!("undo {undo_name}"));
        R::Ok(())
    })
}
fn builder() -> Builder<AnyValue> {
    Reactor::builder("test")
}
/// The report for a step that failed.
fn run_step_error(step: &str, error: &str) -> String {
    format!(
        "# Run Step Error\n\nAn error occurred while attempting to run the `{step}` step.\n\n\
         ## `error`:\n\n{error}"
    )
}

#[test]
fn runs_steps_in_the_order_of_their_dependencies() {
    let reactor = builder()
        .input("a")
        .input(Input::new("b").default(any(10i64)))
        .step(sum("total").argument("x", result("double")).argument("b", input("b")))
        .step(sum("double").argument("x", input("a")).argument("y", input("a")))
        .returns("total")
        .build()
        .unwrap();
    for options in [Options::new(), Options::sync()] {
        assert_eq!(int(&reactor.run([("a", any(1i64))], (), &options).unwrap()), 12);
    }
    let error = reactor.run((), (), &Options::new()).unwrap_err();
    assert_eq!(error.to_string(), "Reactor is missing the following inputs; `:a`");
}

#[test]
fn definitions_are_checked() {
    let message = |builder: Builder<AnyValue>| builder.build().unwrap_err().to_string();
    let cycle = builder()
        .step(sum("a").argument("x", result("b")))
        .step(sum("b").argument("x", result("c")))
        .step(sum("c").wait_for("b"));
    let cycle = message(cycle);
    assert!(cycle.contains("Reactor contains cyclic dependencies."), "{cycle}");
    assert!(cycle.contains("These steps wait for each other: `:b` and `:c`."), "{cycle}");
    let unknown = message(builder().step(sum("a").argument("x", result("b"))));
    let expected = "Step `:a` depends on the result of a step named `:b` which cannot be found";
    assert!(unknown.contains(expected), "{unknown}");
    assert_eq!(
        message(builder().step(sum("a").argument("x", input("b")))),
        "The step `:a` is expecting the Reactor to have an input named `:b` however it is not \
         present."
    );
    assert_eq!(
        message(builder().step(sum("a")).step(sum("a"))),
        "Reactor contains duplicate steps:\n\nThere are 2 steps named `:a`. Step names must be \
         unique."
    );
    let twice = sum("a").argument("x", value(any(1i64))).argument("x", value(any(2i64)));
    assert_eq!(message(builder().step(twice)), "The step `:a` has several arguments named `:x`");
    assert_eq!(
        message(builder().step(sum("a")).returns("b")),
        "Return value `:b` does not correspond with an existing step"
    );
    assert_eq!(message(builder()), "Reactor contains no steps");
    assert_eq!(message(builder().step(Group::new("group"))), "Group contains no steps");
    let nested = Group::new("group").step(sum("a").argument("x", result("missing")));
    let unknown = message(builder().step(nested));
    let expected = "Step `:a` depends on the result of a step named `:missing` which cannot be";
    assert!(unknown.contains(expected), "{unknown}");
    let inner = builder().input("n").step(sum("a").argument("n", input("n"))).build().unwrap();
    let composed = |step: Compose<AnyValue>| message(builder().step(step));
    let missing = composed(Compose::new("inner", inner.clone()));
    assert!(missing.ends_with("Composition contains missing arguments:\n\n  :n"), "{missing}");
    let extra = Compose::new("inner", inner).argument("n", value(any(1i64)));
    let extra = composed(extra.argument("m", value(any(1i64))));
    assert!(extra.ends_with("Composition contains extra arguments:\n\n  :m"), "{extra}");
}

#[test]
fn paths_and_transforms_change_arguments() {
    let user = AnyValue::from_fields(vec![("scores".into(), list(&[1, 2, 3]))]);
    let reactor = builder()
        .input(Input::new("user"))
        .step(
            sum("sum")
                .argument("second", input("user").at("scores").at(1))
                .with_argument(
                    Argument::new("third", input("user").at("scores").at(2))
                        .transform(|value| R::Ok(any(int(&value) * 10))),
                )
                .argument("constant", value(any(100i64)))
                .transform(|mut arguments| {
                    arguments.insert("extra", any(1000i64));
                    R::Ok(arguments)
                }),
        )
        .build()
        .unwrap();
    assert_eq!(int(&reactor.run([("user", user)], (), &Options::new()).unwrap()), 1132);
}

#[test]
fn independent_steps_run_at_the_same_time() {
    let barrier = Arc::new(Barrier::new(3));
    let meet = |name: &str| {
        let barrier = barrier.clone();
        Step::new(name, move |_, _| {
            barrier.wait();
            R::Ok(any(1i64))
        })
    };
    let reactor = builder().step(meet("a")).step(meet("b")).step(meet("c")).build().unwrap();
    reactor.run((), (), &Options::new().max_concurrency(3)).unwrap();
}

#[test]
fn concurrency_is_limited_across_nested_reactors() {
    let (running, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let work = |name: &str| {
        let (running, most) = (running.clone(), most.clone());
        Step::new(name, move |_, _| {
            most.fetch_max(running.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(5));
            running.fetch_sub(1, Ordering::SeqCst);
            R::Ok(any(1i64))
        })
    };
    let inner = builder().step(work("a")).step(work("b")).step(work("c")).build().unwrap();
    let mut outer = builder();
    for index in 0..4 {
        outer = outer.step(Compose::new(format!("inner {index}"), inner.clone()));
    }
    outer.build().unwrap().run((), (), &Options::new().max_concurrency(2)).unwrap();
    // The threads of the composed steps run steps themselves when there are no other threads left.
    let most = most.load(Ordering::SeqCst);
    assert!((1..=2).contains(&most), "{most} steps were running at the same time");
}

#[test]
fn undoes_finished_steps_in_reverse_order() {
    let log = Log::default();
    let reactor = builder()
        .step(logged(&log, "a"))
        .step(logged(&log, "b").wait_for("a"))
        .step(failing("c").wait_for("b"))
        .step(logged(&log, "never").wait_for("c"))
        .build()
        .unwrap();
    let error = reactor.run((), (), &Options::new()).unwrap_err();
    assert_eq!(
        error.to_string(),
        format!("Invalid Error\n\n* {}\n", run_step_error(":c", "oh no"))
    );
    assert_eq!(log.entries(), ["a", "b", "undo b", "undo a"]);
}

#[test]
fn errors_of_undo_are_collected() {
    let log = Log::default();
    let tries = Arc::new(AtomicUsize::new(0));
    let counted = tries.clone();
    let reactor = builder()
        .step(logged(&log, "a"))
        .step(constant("b", 1).wait_for("a").undo(|_, _, _| Err::<(), _>("still there")))
        .step(constant("retries", 1).wait_for("b").undo(move |_, _, _| {
            counted.fetch_add(1, Ordering::SeqCst);
            R::Ok(Undone::Retry(None))
        }))
        .step(failing("c").wait_for("retries"))
        .build()
        .unwrap();
    let error = reactor.run((), (), &Options::new()).unwrap_err();
    let failures: Vec<String> = error.failures.iter().map(Failure::to_string).collect();
    assert_eq!(
        failures,
        [
            "# Undo Step Error\n\nAn error occurred while attempting to undo the step `:b`.\n\n\
             ## `error`:\n\nstill there",
            "# Undo Retries Exceeded Error\n\nMaximum number of retries exceeded while attempting \
             to undo step `:retries`.\n\n## `retry_count`:\n\n5",
            &run_step_error(":c", "oh no")
        ]
    );
    assert_eq!(tries.load(Ordering::SeqCst), 5);
    assert_eq!(log.entries(), ["a", "undo a"]);
}

#[test]
fn compensation_decides_how_to_go_on() {
    let run =
        |step: Step<AnyValue>| builder().step(step).build().unwrap().run((), (), &Options::new());
    let go_on = failing("a").compensate(|error, _, _| {
        assert_eq!(error.to_string(), "oh no");
        R::Ok(Compensation::Continue(any(5i64)))
    });
    assert_eq!(int(&run(go_on).unwrap()), 5);

    let tries = |step: Step<AnyValue>| {
        step.max_retries(2).compensate(|_, _, _| R::Ok(Compensation::Retry(None)))
    };
    let eventually = Step::new("a", |_, context: &Context<AnyValue>| {
        if context.retries_remaining == Some(0) {
            Ok(any(context.current_try as i64))
        } else {
            Err("not yet")
        }
    });
    assert_eq!(int(&run(tries(eventually)).unwrap()), 2);
    let failure = |step| run(step).unwrap_err().failures.remove(0).to_string();
    assert_eq!(failure(tries(failing("a"))), run_step_error(":a", "oh no"));
    let because = failing("a")
        .max_retries(1)
        .compensate(|_, _, _| R::Ok(Compensation::<AnyValue>::retry_because("it is too early")));
    assert_eq!(
        failure(because),
        "# Unknown Error\n\nAn unknown error occurred.\n\n## `error`:\n\nit is too early"
    );
    let retry = Step::new("a", |_, _| R::Ok(Outcome::<AnyValue>::retry())).max_retries(1);
    assert_eq!(
        failure(retry),
        "# Retries Exceeded Error\n\nMaximum number of retries exceeded executing step `:a`.\n\n\
         ## `retry_count`:\n\n2"
    );

    let broken = failing("a").compensate(|_, _, _| Err::<Compensation<AnyValue>, _>("worse"));
    assert_eq!(
        failure(broken),
        "# Compensate Step Error\n\nAn error occurred while attempting to compensate the `:a` \
         step.\n\n## `error`:\n\nworse"
    );
}

#[test]
fn retries_wait_for_the_backoff() {
    let start = std::time::Instant::now();
    let step = Step::new("a", |_, context: &Context<AnyValue>| {
        R::Ok(if context.current_try < 2 { Outcome::retry() } else { Outcome::done(any(1i64)) })
    })
    .backoff(|_, _, context| Some(Duration::from_millis(10 * (context.current_try as u64 + 1))));
    builder().step(step).build().unwrap().run((), (), &Options::new()).unwrap();
    assert!(start.elapsed() >= Duration::from_millis(30));
}

#[test]
fn panics_are_errors() {
    let step = Step::new("a", |_, _| -> R { panic!("oh no") });
    let error = builder().step(step).build().unwrap().run((), (), &Options::new()).unwrap_err();
    assert_eq!(error.failures[0].to_string(), run_step_error(":a", "panicked: oh no"));
}

#[test]
fn guards_skip_steps() {
    let reactor = builder()
        .input("run")
        .step(constant("a", 1).argument("run", input("run")).guard(|arguments, _| {
            match arguments["run"].get_as::<bool>() {
                true => Guard::Continue,
                false => Guard::Skip(Ok(any(2i64))),
            }
        }))
        .step(failing("b").argument("run", input("run")).when(|_, _| false))
        .returns("a")
        .build()
        .unwrap();
    assert_eq!(int(&reactor.run([("run", any(true))], (), &Options::new()).unwrap()), 1);
    assert_eq!(int(&reactor.run([("run", any(false))], (), &Options::new()).unwrap()), 2);
}

#[test]
fn halted_reactors_can_be_resumed() {
    let log = Log::default();
    let reactor = builder()
        .step(logged(&log, "a"))
        .step(Step::new("halt", |_, _| R::Ok(Outcome::halt(any(5i64)))).wait_for("a"))
        .step(sum("b").argument("x", result("halt")).argument("a", result("a")))
        .step(logged(&log, "c").wait_for("b"))
        .returns("b")
        .build()
        .unwrap();
    let mut execution = reactor.start((), ()).unwrap();
    assert!(matches!(execution.run(&Options::new()).unwrap(), Completion::Halted));
    assert_eq!(int(execution.result("halt").unwrap()), 5);
    assert!(execution.result("b").is_none());
    let Completion::Complete(value) = execution.run(&Options::new()).unwrap() else {
        panic!("the reactor should be complete")
    };
    assert_eq!(int(&value), 6);
    let error = execution.run(&Options::new()).unwrap_err();
    assert_eq!(
        error.to_string(),
        "# Reactor State Error\n\nReactor is in an invalid state: `:successful`\n\nExpected \
         states:\n\n  * `:pending`\n  * `:halted`"
    );
    execution.undo().unwrap();
    assert_eq!(log.entries(), ["a", "c", "undo c", "undo a"]);
    let error = execution.undo().unwrap_err();
    assert!(error.to_string().ends_with("`:undone`, expected: `:successful`"), "{error}");

    let error = reactor.run((), (), &Options::new()).unwrap_err();
    assert!(error.to_string().starts_with("The reactor was halted by a step."));
}

#[test]
fn limits_halt_the_reactor() {
    let reactor =
        builder().step(constant("a", 1)).step(constant("b", 2).wait_for("a")).build().unwrap();
    let mut execution = reactor.start((), ()).unwrap();
    let one = Options::new().max_iterations(1);
    assert!(matches!(execution.run(&one).unwrap(), Completion::Halted));
    assert!(execution.result("a").is_some() && execution.result("b").is_none());
    // Finding out that there is nothing left to do needs another iteration
    assert!(matches!(execution.run(&one).unwrap(), Completion::Halted));
    assert!(matches!(execution.run(&one).unwrap(), Completion::Complete(_)));

    let slow = Step::new("a", |_, _| {
        std::thread::sleep(Duration::from_millis(20));
        R::Ok(any(1i64))
    });
    let reactor = builder().step(slow).step(constant("b", 2).wait_for("a")).build().unwrap();
    let mut execution = reactor.start((), ()).unwrap();
    let options = Options::new().timeout(Duration::from_millis(5));
    assert!(matches!(execution.run(&options).unwrap(), Completion::Halted));
    assert!(execution.result("a").is_some());
}

#[test]
fn paused_steps_find_their_state() {
    let step = Step::new("a", |_, context: &Context<AnyValue>| {
        R::Ok(match context.paused_state::<i64>() {
            Some(state) => Outcome::done(any(*state)),
            None => Outcome::pause(7i64),
        })
    });
    let inner = builder().step(step).build().unwrap();
    // Reactors inside of steps pause together with the outer one.
    let numbers = Map::new("map", value(list(&[1, 2])))
        .step(Compose::new("inner", inner))
        .step(sum("add").argument("n", element("map")).argument("x", result("inner")))
        .batch_size(1);
    let group = Group::new("group").step(numbers);
    let reactor = builder().step(group).build().unwrap();
    let mut execution = reactor.start((), ()).unwrap();
    let mut halts = 0;
    let value = loop {
        match execution.run(&Options::new()).unwrap() {
            Completion::Halted => halts += 1,
            Completion::Complete(value) => break value,
        }
    };
    assert_eq!(halts, 2);
    assert_eq!(ints(&Value::get(&value, &"map".into()).unwrap()), [8, 9]);
}

#[test]
fn steps_can_add_steps() {
    let log = Log::default();
    let more = logged(&log, "more");
    let step = Step::new("a", move |_, _| {
        let result = sum("a").argument("x", result("more")).argument("y", value(any(10i64)));
        R::Ok(Outcome::done(any(0i64)).with_steps(vec![more.clone(), result]))
    });
    let reactor = builder().step(step).step(sum("b").argument("a", result("a"))).build().unwrap();
    assert_eq!(int(&reactor.run((), (), &Options::new()).unwrap()), 11);
    assert_eq!(log.entries(), ["more"]);
}

#[test]
fn composed_reactors_are_undone() {
    let log = Log::default();
    let inner = Reactor::builder("inner")
        .input("n")
        .step(logged(&log, "a"))
        .step(sum("b").argument("n", input("n")).argument("a", result("a")))
        .build()
        .unwrap();
    let outer = |last: Step<AnyValue>| {
        builder()
            .step(Compose::new("inner", inner.clone()).argument("n", value(any(5i64))))
            .step(last.argument("inner", result("inner")))
            .build()
            .unwrap()
    };
    assert_eq!(int(&outer(sum("last")).run((), (), &Options::new()).unwrap()), 6);
    outer(failing("last")).run((), (), &Options::new()).unwrap_err();
    assert_eq!(log.entries(), ["a", "a", "undo a"]);
}

#[test]
fn map_runs_steps_for_each_item() {
    let undone = Log::default();
    let log = undone.clone();
    let map = |fail_at: i64| {
        let log = log.clone();
        let double = Step::new("double", move |arguments, _| {
            let n = int(&arguments["n"]);
            if n == fail_at { Err("too much") } else { Ok(any(n * 2)) }
        })
        .argument("n", element("map"))
        .undo(move |value, _, _| {
            log.push(int(value).to_string());
            R::Ok(())
        });
        let add = sum("add").argument("n", result("double")).argument("offset", input("offset"));
        let map = Map::new("map", input("numbers")).step(double).step(add);
        let map = map.batch_size(2).allow_async(fail_at == 0);
        builder().input("numbers").input("offset").step(map).build().unwrap()
    };
    let inputs = [("numbers", list(&[1, 2, 3, 4, 5])), ("offset", any(1i64))];
    let result = map(0).run(inputs.clone(), (), &Options::new()).unwrap();
    assert_eq!(ints(&result), [3, 5, 7, 9, 11]);
    let error = map(4).run(inputs, (), &Options::new()).unwrap_err();
    let step = "{Reactor.Step.Map, :map, :double, 3}";
    assert_eq!(error.failures[0].to_string(), run_step_error(step, "too much"));
    assert_eq!(undone.entries(), ["6", "4", "2"]);
}

#[test]
fn switch_chooses_steps() {
    let reactor = builder()
        .input("n")
        .step(
            Switch::new("switch", input("n"))
                .matches(
                    |n| int(n) < 0,
                    Nested::new().step(constant("negative", -1)).returns("negative"),
                )
                .matches(|n| int(n) == 0, Nested::new().step(constant("zero", 0)))
                .matches(
                    |n| int(n) > 100,
                    Nested::new()
                        .step(sum("big").argument("n", input("n")))
                        .step(constant("other", 0))
                        .returns("big"),
                )
                .default(Nested::new().step(failing("unexpected"))),
        )
        .build()
        .unwrap();
    let run = |n: i64| reactor.run([("n", any(n))], (), &Options::new());
    assert_eq!(int(&run(-5).unwrap()), -1);
    assert_eq!(int(&run(500).unwrap()), 500);
    assert!(run(5).is_err());
    // Without a step to return, the result is nil
    assert_eq!(run(0).unwrap().get_as::<()>(), ());
}

#[test]
fn around_and_group_wrap_steps() {
    let log = Log::default();
    let (around, before) = (log.clone(), log.clone());
    let reactor = builder()
        .input("fail")
        .step(
            Around::<AnyValue>::new("around", move |arguments, _, run| {
                around.push("start");
                let results = run()?;
                around.push("end");
                if arguments["fail"].get_as::<bool>() {
                    return Err(StepError::from("changed my mind"));
                }
                Ok(results["a"].clone())
            })
            .argument("fail", input("fail"))
            .step(logged(&log, "a"))
            .step(logged(&log, "b").wait_for("a")),
        )
        .step(
            Group::<AnyValue>::new("group")
                .before_all(move |arguments, context| {
                    before.push("before");
                    R::Ok((arguments, context.with("extra", any(5i64))))
                })
                .step(Step::new("c", |_, context: &Context<AnyValue>| {
                    R::Ok(context.get("extra").unwrap().clone())
                }))
                .step(sum("d").argument("c", result("c")).argument("a", result("around")))
                .after_all(|results| R::Ok(any(int(&results["c"]) * int(&results["d"])))),
        )
        .build()
        .unwrap();
    let run = |fail| reactor.run([("fail", any(fail))], (), &Options::sync());
    assert_eq!(int(&run(false).unwrap()), 30);
    assert_eq!(log.entries(), ["start", "a", "b", "end", "before"]);
    assert!(run(true).is_err());
    assert_eq!(log.entries()[5..], ["start", "a", "b", "end", "undo b", "undo a"]);
}

#[test]
fn recurse_repeats_a_reactor() {
    let next = Reactor::builder("next")
        .input("n")
        .step(sum("next").argument("n", input("n")).argument("one", value(any(1i64))))
        .step(collect("result").argument("n", result("next")))
        .build()
        .unwrap();
    let n = |value: &AnyValue| int(&Value::get(value, &"n".into()).unwrap());
    let run = |recurse: Recurse<AnyValue>| {
        let recurse = recurse.argument("n", value(any(0i64)));
        n(&builder().step(recurse).build().unwrap().run((), (), &Options::new()).unwrap())
    };
    assert_eq!(run(Recurse::new("r", next.clone()).exit_when(move |value| n(value) == 7)), 7);
    assert_eq!(run(Recurse::new("r", next.clone()).max_iterations(3)), 3);
    let error = builder().step(Recurse::new("r", next)).build().unwrap_err();
    assert!(error.to_string().starts_with("# Missing constraints for recursion."));
}

#[test]
fn helpers() {
    let printed = Log::default();
    let sink = printed.clone();
    let user = AnyValue::from_fields(vec![("name".into(), any("Ada"))]);
    let reactor = builder()
        .input("user")
        .step(debug("debug", move |text| sink.push(text)).argument("user", input("user")))
        .step(
            template("text", "{{{user.name}}} is {n}", any)
                .argument("user", input("user"))
                .argument("n", value(any(5i64))),
        )
        .build()
        .unwrap();
    let text = reactor.run([("user", user)], (), &Options::new()).unwrap();
    assert_eq!(text.to_text(), "{Ada} is 5");
    assert!(printed.entries()[0].starts_with("# Debug information for step `:debug`."));

    let flunk = flunk("fail", "no {what}").argument("what", value(any("way")));
    let error = builder().step(flunk).build().unwrap().run((), (), &Options::new()).unwrap_err();
    assert_eq!(error.failures[0].to_string(), run_step_error(":fail", "no way"));
    let failure = error.find::<ForcedFailure<AnyValue>>().unwrap();
    assert_eq!(failure.arguments["what"].get_as::<&str>(), "way");
}

struct Recorder {
    log: Log,
    installed: Arc<Mutex<Vec<std::thread::ThreadId>>>,
}
impl Middleware<AnyValue> for Recorder {
    fn init(&self, context: Context<AnyValue>) -> R<Context<AnyValue>> {
        self.log.push("init");
        Ok(context.with("rate", any(3i64)))
    }
    fn complete(&self, result: AnyValue, _: &Context<AnyValue>) -> R {
        self.log.push("complete");
        Ok(any(int(&result) + 1))
    }
    fn error(&self, _: &ReactorError, _: &Context<AnyValue>) -> Option<ReactorError> {
        self.log.push("error");
        None
    }
    fn halt(&self, context: Context<AnyValue>) -> R<Context<AnyValue>> {
        self.log.push("halt");
        Ok(context)
    }
    fn event(&self, event: &Event<'_, AnyValue>, step: &Step<AnyValue>, _: &Context<AnyValue>) {
        let event = match event {
            Event::RunStart { .. } => "start",
            Event::RunComplete { .. } => "done",
            Event::RunError { .. } => "failed",
            Event::UndoComplete => "undone",
            Event::ThreadStart => "thread",
            _ => return,
        };
        self.log.push(format!("{} {event}", step.name));
    }
    fn thread_context(&self, _: &Context<AnyValue>) -> Option<Box<dyn FnOnce() + Send>> {
        let installed = self.installed.clone();
        Some(Box::new(move || installed.lock().unwrap().push(std::thread::current().id())))
    }
}

#[test]
fn middleware_follows_everything() {
    let log = Log::default();
    let installed = Arc::new(Mutex::new(vec![]));
    let recorder = || Recorder { log: log.clone(), installed: installed.clone() };
    let rate = Step::new("rate", |_, context: &Context<AnyValue>| {
        R::Ok(context.get("rate").unwrap().clone())
    });
    let inner = builder().step(rate).build().unwrap();
    let reactor =
        builder().step(Compose::new("inner", inner)).middleware(recorder()).build().unwrap();
    assert_eq!(int(&reactor.run((), (), &Options::new()).unwrap()), 4);
    let expected = [
        "init",
        "inner start",
        "inner done",
        "{:compose, :inner} start",
        "{:compose, :inner} done",
        "inner start",
        "inner done",
        "complete",
    ];
    assert_eq!(log.entries(), expected);
    assert!(installed.lock().unwrap().is_empty());

    let undo = Log::default();
    let reactor = builder()
        .step(logged(&undo, "a").run_async(false))
        .step(logged(&undo, "b"))
        .step(failing("c").wait_for("a").wait_for("b"))
        .middleware(recorder())
        .build()
        .unwrap();
    reactor.run((), (), &Options::new().max_concurrency(2)).unwrap_err();
    assert_eq!(installed.lock().unwrap().len(), 1);
    assert_eq!(log.entries().last().unwrap(), "error");
    assert_eq!(log.entries().iter().filter(|entry| *entry == "b thread").count(), 1);
    assert_eq!(log.entries().iter().filter(|entry| entry.ends_with("undone")).count(), 2);
}

/// Changes the results and errors of a reactor.
struct Replace(i64);
impl Middleware<AnyValue> for Replace {
    fn complete(&self, result: AnyValue, _: &Context<AnyValue>) -> R {
        match int(&result) {
            0 => Err("zero".into()),
            n => Ok(any(n * 10 + self.0)),
        }
    }
    fn error(&self, error: &ReactorError, _: &Context<AnyValue>) -> Option<ReactorError> {
        assert!(matches!(error.failures[0], Failure::Run { .. }));
        Some(Failure::Middleware("replaced".into()).into())
    }
}
#[test]
fn middleware_changes_results_and_errors() {
    let log = Log::default();
    let run = |n: i64| {
        let last = if n < 0 { failing("b") } else { constant("b", n) };
        let steps = builder().step(logged(&log, "a")).step(last.wait_for("a"));
        let reactor = steps.middleware(Replace(1)).build().unwrap();
        reactor.run((), (), &Options::new())
    };
    assert_eq!(int(&run(3).unwrap()), 31);
    assert_eq!(run(-1).unwrap_err().to_string(), "replaced");
    assert_eq!(log.entries(), ["a", "a", "undo a"]);
    // The steps are done, so they are not undone
    assert_eq!(run(0).unwrap_err().to_string(), "zero");
    assert_eq!(log.entries()[3..], ["a"]);

    let two = builder().step(constant("a", 5)).middleware(Replace(1)).middleware(Replace(2));
    assert_eq!(int(&two.build().unwrap().run((), (), &Options::new()).unwrap()), 521);
}

#[test]
fn guards_can_do_what_steps_can_do() {
    let run = |guard: fn() -> Guard<AnyValue>| {
        let step = constant("a", 1).guard(move |_, _| guard()).max_retries(1);
        let mut execution = builder().step(step).build().unwrap().start((), ()).unwrap();
        execution.run(&Options::new()).map_err(|error| error.failures[0].to_string())
    };
    let done = |result| match result {
        Ok(Completion::Complete(value)) => int(&value),
        _ => panic!("the reactor should be complete"),
    };
    assert_eq!(done(run(|| Guard::Continue)), 1);
    assert_eq!(done(run(|| Guard::Become(Outcome::done(any(2i64))))), 2);
    assert!(matches!(run(|| Guard::Become(Outcome::halt(any(3i64)))), Ok(Completion::Halted)));
    let error = run(|| Guard::Become(Outcome::retry())).err().unwrap();
    assert!(error.starts_with("# Retries Exceeded Error"), "{error}");
    let error = run(|| Guard::Skip(Err("no".into()))).err().unwrap();
    assert!(error.ends_with("An unknown error occurred.\n\n## `error`:\n\nno"), "{error}");
}

#[test]
fn missing_paths_are_errors() {
    let user = AnyValue::from_fields(vec![("name".into(), any("Ada"))]);
    let step = constant("a", 1).argument("age", value(user).at("name").at("age"));
    let error = builder().step(step).build().unwrap().run((), (), &Options::new()).unwrap_err();
    assert_eq!(
        error.failures[0].to_string(),
        "# Argument Subpath Error\n\nThe step `:a` is expecting the value for argument `:age` to be \
         able to be subpathed via `[:name, :age]` however key `:age` not present in map at path \
         `[:name]`."
    );
}

#[test]
fn nested_steps_see_everything_around_them() {
    let inner = Map::new("inner", element("outer").at(1))
        .step(
            sum("add")
                .argument("item", element("inner"))
                .argument("first", element("outer").at(0))
                .argument("sibling", result("sibling"))
                .argument("outside", result("outside")),
        )
        .step(
            Switch::new("switch", element("inner"))
                .matches(
                    |n| int(n) > 5,
                    Nested::new()
                        .step(sum("big").argument("n", result("add")).argument("n2", input("n")))
                        .returns("big"),
                )
                .default(Nested::new().step(constant("small", 0)).returns("small")),
        );
    let outer = Map::new("outer", input("lists"))
        .argument("extra", value(any(100i64)))
        .step(sum("sibling").argument("n", element("outer").at(0)))
        .step(inner)
        .step(
            Group::new("group")
                .argument("renamed", result("sibling"))
                .step(sum("grouped").argument("a", input("renamed")).argument("b", input("n")))
                .after_all(|results| R::Ok(results["grouped"].clone())),
        )
        .step(collect("all").argument("inner", result("inner")).argument("group", result("group")));
    let reactor = builder()
        .input("lists")
        .input(Input::new("n").transform(|n| R::Ok(any(int(&n) * 1000))))
        .step(constant("outside", 10_000))
        .step(outer)
        .build()
        .unwrap();
    let pair = |n: i64, items: &[i64]| AnyValue::from_items(vec![any(n), list(items)]);
    let lists = AnyValue::from_items(vec![pair(1, &[5, 6]), pair(2, &[7])]);
    for options in [Options::new(), Options::sync()] {
        let inputs = [("lists", lists.clone()), ("n", any(3i64))];
        let result = reactor.run(inputs, (), &options).unwrap();
        let field = |value: &AnyValue, name: &str| Value::get(value, &name.into()).unwrap();
        let items = result.items().unwrap();
        // The argument of a map is passed on to the steps inside of it, which can be a map as well
        let (extra, sibling) = (100, [101, 102]);
        let add =
            |outer: usize, item: i64| 10_000 + extra + sibling[outer] + outer as i64 + 1 + item;
        assert_eq!(ints(&field(&items[0], "inner")), [0, add(0, 6) + 3000]);
        assert_eq!(ints(&field(&items[1], "inner")), [add(1, 7) + 3000]);
        assert_eq!(int(&field(&items[1], "group")), sibling[1] + 3000);
        assert_eq!(int(&field(&items[1], "extra")), 100);
    }
}

#[test]
fn abandoned_steps_run_again() {
    let runs = Arc::new(AtomicUsize::new(0));
    let counted = runs.clone();
    let slow = Step::new("slow", move |_, _| {
        if counted.fetch_add(1, Ordering::SeqCst) == 0 {
            std::thread::sleep(Duration::from_millis(200));
        }
        R::Ok(any(1i64))
    });
    let halt = Step::new("halt", |_, _| R::Ok(Outcome::<AnyValue>::halt(any(5i64))));
    let steps = builder().step(slow).step(halt.run_async(false)).returns("slow");
    let mut execution = steps.build().unwrap().start((), ()).unwrap();
    let options = Options::new().halt_timeout(Some(Duration::from_millis(10))).max_concurrency(4);
    assert!(matches!(execution.run(&options).unwrap(), Completion::Halted));
    assert!(execution.result("slow").is_none());
    assert!(matches!(execution.run(&options).unwrap(), Completion::Complete(_)));
    assert_eq!(runs.load(Ordering::SeqCst), 2);
}

#[test]
fn diagrams() {
    let reactor = Reactor::<AnyValue>::builder("Sum")
        .input("n")
        .step(sum("double").argument("a", input("n")).argument("b", value(any(5i64))))
        .step(Group::new("group").step(sum("inner").argument("n", result("double"))))
        .step(constant("last", 1).wait_for("group").describe("The \"end\""))
        .build()
        .unwrap();
    let plain = reactor.to_mermaid(MermaidOptions::default());
    // The ids are hashes, and only have to be the same for the same thing
    let mut names: Vec<String> = vec![];
    let mut readable = String::new();
    for part in plain.split_inclusive(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
        let word = part.trim_end_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_');
        let (kind, number) = word.rsplit_once('_').unwrap_or((word, ""));
        if number.parse::<u32>().is_err() {
            readable.push_str(part);
            continue;
        }
        let index = names.iter().position(|name| name == word).unwrap_or_else(|| {
            names.push(word.to_owned());
            names.len() - 1
        });
        readable.push_str(&format!("{kind}_{index}{}", &part[word.len()..]));
    }
    assert_eq!(
        readable,
        r#"flowchart LR
    start{"Start"}
    start==>reactor_Sum
    subgraph reactor_Sum["Sum"]
        direction LR
        input_0>"Input n"]
        input_0 -->|a|step_1
        value_2{{"`5`"}}
        value_2 -->|b|step_1
        step_1["double(Reactor.Step.AnonFn)"]
        step_3["group(Reactor.Step.Group)"]
        step_3 -->|_|step_4
        step_4["last(Reactor.Step.AnonFn)"]
        return_Sum{"Return"}
        step_4==>return_Sum
    end
"#
    );
    let expanded = reactor.to_mermaid(MermaidOptions {
        direction: Direction::TopToBottom,
        expand: true,
        describe: true,
    });
    assert!(expanded.starts_with("flowchart TB"));
    assert!(expanded.contains("[\"{Reactor.Step.Group, :group}\"]"), "{expanded}");
    assert!(expanded.contains("**inner \\(Reactor.Step.AnonFn\\)**"), "{expanded}");
    assert!(expanded.contains("The &quot;end&quot;"), "{expanded}");
}
