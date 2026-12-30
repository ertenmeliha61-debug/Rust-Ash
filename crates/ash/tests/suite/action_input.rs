//! Building and running of inputs for generic actions.

use ash::Subject;
use ash::action_input::InputPhase;
use ash::prelude::*;
use std::sync::{Arc, Mutex};

domain! {
    pub TestDomain, name: "ActionInputTest.Domain", validate_config_inclusion?: false;
    resources { allow_unregistered? true }
}

resource! {
    pub Post, name: "ActionInputTest.Post", domain: TestDomain;
    actions {
        action :example, :boolean {
            argument :arg, :string, allow_nil?: true, public?: true
            argument :private_arg, :string, allow_nil?: true, public?: false
            run |_input, _context| Ok(true)
        }
        action :echo, :map {
            argument :input, :string, allow_nil?: false
            argument :tags, {:array, :string}
            argument :count, :integer, default: 1, constraints: [max: 10]
            argument :secret, :string, public?: false
            run |input, _context| Ok(Value::map(
                input.arguments.iter().map(|(k, v)| (Value::Atom(*k), v.clone())).collect()
            ))
        }
        action :log_in, :boolean {
            argument :name, :string
            argument :password, :string, sensitive?: true
            run |_input, _context| Ok(true)
        }
        action :skipping, :string {
            argument :input, :string
            skip_unknown_inputs [:page]
            run |input, _context| Ok(input.get_argument("input"))
        }
        action :nothing { run |_input, _context| Ok(()) }
        action :set_context, :string {
            argument :input, :string, allow_nil?: false
            prepare set_context(%{test_context: true})
            run |input, _context| {
                let set = input.context.get_atom("test_context").is_some();
                Ok(if set { "context_set" } else { "no_context" })
            }
        }
        action :before_action, :string {
            argument :input, :string, allow_nil?: false
            prepare before_action(|input, _context| {
                let given = input.get_argument("input");
                input.set_argument("input", format!("modified_{given}"))
            })
            run |input, _context| Ok(input.get_argument("input"))
        }
        action :after_action, :string {
            argument :input, :string, allow_nil?: false
            prepare after_action(|_input, result, _context| {
                Ok(Value::from(format!("after_{result}")))
            })
            run |input, _context| Ok(input.get_argument("input"))
        }
        action :function_preparation, :string {
            argument :input, :string, allow_nil?: false
            prepare |input, _context| {
                let given = input.get_argument("input");
                input.set_argument("input", format!("function_{given}"))
            }
            run |input, _context| Ok(input.get_argument("input"))
        }
        action :validated_action, :string {
            argument :input, :string, allow_nil?: false
            validate action_is(:validated_action)
            run |input, _context| Ok(input.get_argument("input"))
        }
        action :validated_status, :string {
            argument :status, :string, allow_nil?: false
            argument :input, :string, allow_nil?: false
            validate argument_equals(:status, "active")
            run |input, _context| Ok(input.get_argument("input"))
        }
        action :validated_role, :string {
            argument :role, :string, allow_nil?: false
            argument :input, :string, allow_nil?: false
            validate argument_in(:role, ["admin", "user", "moderator"])
            run |input, _context| Ok(input.get_argument("input"))
        }
        action :validated_presence, :string {
            argument :required_field, :string, allow_nil?: true
            argument :input, :string, allow_nil?: false
            validate present(:required_field)
            run |input, _context| Ok(input.get_argument("input"))
        }
        action :validated_match, :string {
            argument :email, :string, allow_nil?: false
            argument :input, :string, allow_nil?: false
            validate match(:email, r"@")
            run |input, _context| Ok(input.get_argument("input"))
        }
        action :validated_confirmation, :string {
            argument :password, :string, allow_nil?: false
            argument :password_confirmation, :string, allow_nil?: false
            argument :input, :string, allow_nil?: false
            validate confirm(:password, :password_confirmation)
            run |input, _context| Ok(input.get_argument("input"))
        }
        action :validated_age, :string {
            argument :age, :integer, allow_nil?: false
            argument :input, :string, allow_nil?: false
            validate compare(:age, greater_than: 18)
            run |input, _context| Ok(input.get_argument("input"))
        }
        action :conditional, :string {
            argument :input, :string
            argument :strict, :boolean, default: false
            validate string_length(:input, max: 3) {
                where argument_equals(:strict, true)
                message "is too long"
            }
            validate match(:input, r"^a") { only_when_valid? true }
            prepare set_context(%{prepared: true}) { where argument_equals(:strict, true) }
            run |input, _context| Ok(input.get_argument("input"))
        }
        action :late, :string {
            argument :input, :string
            validate match(:input, r"^a") { before_action? true }
            run |input, _context| Ok(input.get_argument("input"))
        }
        action :handled, :string {
            argument :input, :string, allow_nil?: false
            error_handler |_input, error| vec![AshError::unknown(format!("handled: {error}"))]
            run |_input, _context| -> Result<&str> { Err("failed".into()) }
        }
    }
}

resource! {
    pub Address, name: "ActionInputTest.Address", data_layer: :embedded;
    attributes {
        attribute :city, :string, public?: true
        attribute :of, :string, public?: true
    }
    changes {
        change |changeset, _context| {
            let name = match ash::types::embedded::source(&changeset.context) {
                Some(Subject::ActionInput(input)) => input.get_argument("name"),
                source => panic!("{source:?}"),
            };
            changeset.force_change_attribute("of", name)
        }
    }
}
resource! {
    pub Mailer, name: "ActionInputTest.Mailer", domain: TestDomain;
    actions {
        action :send, :string {
            argument :name, :string
            argument :to, Address
            run |input, _context| Ok(input.get_argument("to").field("of"))
        }
    }
}

fn input(action: &str, params: impl Into<Map>) -> ActionInput {
    ActionInput::for_action(Post, action, params, ())
}
fn run(action: &str, params: impl Into<Map>) -> Result<Value> {
    ash::run_action(input(action, params), ())
}
#[track_caller]
fn assert_invalid(result: Result<Value>) {
    assert_eq!(result.unwrap_err().class(), ErrorClass::Invalid);
}

mod for_action {
    use super::*;

    #[test]
    fn unknown_actions() {
        for name in ["invalid_action_name", "ExAmple"] {
            let error = ActionInput::new(Post).with_action(name, (), ()).to_error().unwrap();
            assert_eq!(error.class(), ErrorClass::Invalid);
            assert!(error.to_string().contains("No such action"), "{error}");
        }
    }

    #[test]
    fn casts_arguments() {
        let input = input("echo", map! { ("input"): 1, ("count"): "3", ("tags"): ["a", "b"] });
        assert!(!input.valid);
        let input = super::input("echo", map! { ("input"): "1", ("count"): "3", tags: ["a", "b"] });
        assert!(input.valid, "{:?}", input.errors);
        assert_eq!(input.get_argument("count"), Value::from(3));
        assert_eq!(input.get_argument("tags"), Value::from(vec!["a", "b"]));
        assert_eq!(input.params.get_str("count"), Some(&"3".into()));
    }

    #[test]
    fn lists_can_be_given_with_indexes() {
        let tags = map! { ("1"): "b", ("0"): "a" };
        let input = input("echo", map! { input: "x", tags: tags });
        assert_eq!(input.get_argument("tags"), Value::from(vec!["a", "b"]));
    }

    #[test]
    fn invalid_arguments_keep_the_given_value() {
        let input = input("echo", map! { input: "x", count: 11 });
        assert_eq!(input.get_argument("count"), Value::from(11));
        let [error] = &input.errors[..] else { panic!("{:?}", input.errors) };
        assert_eq!(error.kind(), ErrorKind::InvalidActionArgument);
        assert_eq!(error.get("field"), Some(&atom!("count").into()));
        assert!(error.to_string().contains("must be less than or equal to 10"), "{error}");
    }

    #[test]
    fn missing_arguments() {
        for params in [map! {}, map! { input: Value::Nil }] {
            let input = input("echo", params);
            let [error] = &input.errors[..] else { panic!("{:?}", input.errors) };
            assert_eq!(error.kind(), ErrorKind::Required);
            assert!(error.to_string().contains("argument input is required"), "{error}");
        }
    }

    #[test]
    fn defaults_are_for_omitted_arguments() {
        assert_eq!(input("echo", map! { input: "x" }).get_argument("count"), Value::from(1));
        let explicit = input("echo", map! { input: "x", count: Value::Nil });
        assert_eq!(explicit.fetch_argument("count"), Some(Value::Nil));
    }

    #[test]
    fn unknown_inputs() {
        let input = input("echo", map! { input: "x", ("inptu"): 1 });
        let [error] = &input.errors[..] else { panic!("{:?}", input.errors) };
        assert_eq!(error.kind(), ErrorKind::NoSuchInput);
        assert!(error.to_string().contains("No such input `inptu`"), "{error}");
        assert!(error.to_string().contains("Did you mean"), "{error}");
    }

    #[test]
    fn unknown_inputs_can_be_skipped() {
        assert!(input("echo", map! { input: "x", ("_unused"): 1 }).valid);
        assert!(input("skipping", map! { page: 1 }).valid);
        assert!(input("skipping", map! { ("page"): 1 }).valid);
        assert!(!input("skipping", map! { size: 1 }).valid);
        let build = |opts: Opts| ActionInput::for_action(Post, "example", map! { other: 1 }, opts);
        assert!(build(opts! { skip_unknown_inputs: ["other"] }).valid);
        assert!(build(opts! { skip_unknown_inputs: ["*"] }).valid);
        assert!(!build(opts! { skip_unknown_inputs: ["another"] }).valid);
    }

    #[test]
    fn private_arguments_are_not_inputs() {
        let given = input("example", map! { private_arg: "x" });
        assert_eq!(given.errors[0].kind(), ErrorKind::NoSuchInput);

        let opts = opts! { private_arguments: map! { private_arg: "x" } };
        let given = ActionInput::for_action(Post, "example", (), opts);
        assert!(given.valid);
        assert_eq!(given.get_argument("private_arg"), Value::from("x"));

        let given = input("example", ()).set_private_argument("arg", "x");
        let message = "can't set public arguments with set_private_argument/3";
        assert!(given.errors[0].to_string().contains(message));
    }

    #[test]
    fn arguments_can_be_changed() {
        let given = input("example", ()).set_arguments(map! { arg: "a", unknown: 1 });
        assert_eq!(given.arguments.len(), 1);
        assert_eq!(given.delete_argument("arg").fetch_argument("arg"), None);
        assert!(ActionInput::new(Post).set_argument("arg", 1).arguments.is_empty());
    }

    #[test]
    fn embedded_resources_know_the_input() {
        let params = map! { name: "fred", to: map! { city: "Taipei" } };
        let input = ActionInput::for_action(Mailer, "send", params, ());
        assert_eq!(ash::run_action(input, ()).unwrap(), Value::from("fred"));
    }

    #[test]
    fn options_are_kept() {
        let opts = opts! {
            actor: "me",
            tenant: "org",
            authorize: false,
            context: map! { shared: map! { a: 1 }, b: 2 },
        };
        let input = ActionInput::for_action(Post, "example", (), opts);
        assert_eq!(input.private.actor, Some("me".into()));
        assert_eq!(input.private.authorize, Some(false));
        assert_eq!(input.tenant, Some("org".into()));
        assert_eq!(input.to_tenant, Some("org".into()));
        assert_eq!(input.context.get_atom("a"), Some(&1.into()));
        assert_eq!(input.context.get_atom("b"), Some(&2.into()));
    }
}

mod errors {
    use super::*;

    #[test]
    fn plain_messages_and_keywords() {
        let input = input("example", ()).add_error("no").add_error(kw! {
            fields: ["arg", "private_arg"],
            message: "must be %{min}",
            min: 3,
        });
        assert!(!input.valid);
        let fields: Vec<_> = input.errors.iter().filter_map(|e| e.get_field()).collect();
        assert_eq!(fields, ["arg", "private_arg"]);
        assert_eq!(input.errors.len(), 3);
        assert!(input.errors.iter().all(|e| e.kind() == ErrorKind::InvalidActionArgument));
        assert!(input.errors[1].to_string().contains("must be 3"), "{}", input.errors[1]);
    }

    #[test]
    fn handlers_change_or_drop_errors() {
        let renamed = input("example", ())
            .handle_errors(|_input, error| vec![error.message("changed")])
            .add_error("no");
        assert_eq!(renamed.errors[0].get_message(), Some("changed"));
        let ignored = input("example", ()).handle_errors(|_, _| vec![]).add_error("no");
        assert!(!ignored.valid && ignored.errors.is_empty());
        assert!(ignored.to_error().is_some());
    }

    #[test]
    fn error_handler_of_the_action() {
        let message = |result: Result<Value>| result.unwrap_err().to_string();
        assert!(message(run("handled", ())).contains("handled"));
        assert!(message(run("handled", map! { input: "x" })).contains("handled"));
    }
}

mod preparations {
    use super::*;

    fn result(action: &str) -> Value {
        run(action, map! { input: "test" }).unwrap()
    }

    #[test]
    fn work_with_generic_actions() {
        assert_eq!(result("set_context"), Value::from("context_set"));
        assert_eq!(result("before_action"), Value::from("modified_test"));
        assert_eq!(result("after_action"), Value::from("after_test"));
        assert_eq!(result("function_preparation"), Value::from("function_test"));
    }

    #[test]
    fn conditions() {
        let strict = input("conditional", map! { input: "abc", strict: true });
        assert!(strict.valid && strict.context.get_atom("prepared").is_some());
        let lax = input("conditional", map! { input: "abc" });
        assert!(lax.valid && lax.context.get_atom("prepared").is_none());
    }
}

mod validations {
    use super::*;

    #[test]
    fn work_with_generic_actions() {
        assert_eq!(run("validated_action", map! { input: "test" }).unwrap(), Value::from("test"));
        let cases = [
            ("validated_status", "status", ["active", "inactive"]),
            ("validated_role", "role", ["admin", "invalid"]),
            ("validated_match", "email", ["test@example.com", "invalid-email"]),
            ("validated_age", "age", ["25", "15"]),
        ];
        for (action, argument, [good, bad]) in cases {
            let run = |value| run(action, map! { input: "test" }.with(argument, value));
            assert_eq!(run(good).unwrap(), Value::from("test"), "{action}");
            assert_invalid(run(bad));
        }
    }

    #[test]
    fn presence_and_confirmation() {
        assert!(run("validated_presence", map! { input: "a", required_field: "b" }).is_ok());
        assert_invalid(run("validated_presence", map! { input: "a" }));
        let confirm = |confirmation: &str| {
            let params =
                map! { password: "secret", password_confirmation: confirmation, input: "test" };
            run("validated_confirmation", params)
        };
        assert_eq!(confirm("secret").unwrap(), Value::from("test"));
        assert_invalid(confirm("different"));
    }

    #[test]
    fn conditions_and_messages() {
        let lax = input("conditional", map! { input: "abcd" });
        assert!(lax.valid);
        let strict = input("conditional", map! { input: "xbcd", strict: true });
        let [error] = &strict.errors[..] else { panic!("{:?}", strict.errors) };
        assert!(error.to_string().contains("is too long"), "{error}");
        assert_eq!(input("conditional", map! { input: "xb", strict: true }).errors.len(), 1);
    }

    #[test]
    fn before_the_action() {
        let late = input("late", map! { input: "b" });
        assert!(late.valid && late.before_action.len() == 1);
        assert_invalid(run("late", map! { input: "b" }));
        assert!(run("late", map! { input: "a" }).is_ok());
    }
}

mod hooks {
    use super::*;

    type Log = Arc<Mutex<Vec<String>>>;

    fn note(log: &Log, text: impl Into<String>) {
        log.lock().unwrap().push(text.into());
    }

    #[test]
    fn run_in_their_phase_and_order() {
        let log = Log::default();
        let entry = |name: &'static str| {
            let log = log.clone();
            move |phase: InputPhase| note(&log, format!("{name} {phase:?}"))
        };
        let [before, first, after, after_transaction] =
            ["before", "first", "after", "after transaction"].map(entry);
        let [before_transaction, around] = ["before transaction", "around"].map(entry);
        let input = input("skipping", map! { input: "x" })
            .before_action(move |input| {
                before(input.phase);
                input
            })
            .before_action_first(move |input| {
                first(input.phase);
                input
            })
            .after_action(move |input, value| {
                after(input.phase);
                Ok(Value::from(format!("{value}!")))
            })
            .before_transaction(move |input| {
                before_transaction(input.phase);
                Ok(input)
            })
            .after_transaction(move |input, result| {
                after_transaction(input.phase);
                result.map(|value| Value::from(format!("{value}?")))
            })
            .around_transaction(move |input, run| {
                around(input.phase);
                let result = run(input);
                around(InputPhase::AfterTransaction);
                result
            });
        assert_eq!(ash::run_action(input, ()).unwrap(), Value::from("x!?"));
        let expected = [
            "around Pending",
            "before transaction Pending",
            "first BeforeAction",
            "before BeforeAction",
            "after AfterAction",
            "after transaction AfterTransaction",
            "around AfterTransaction",
        ];
        assert_eq!(*log.lock().unwrap(), expected);
    }

    #[test]
    fn errors_stop_the_action() {
        let result = ash::run_action(
            input("example", ())
                .before_action(|input| input.add_error("stop"))
                .before_action(|_| -> ActionInput { panic!("runs after an error") }),
            (),
        );
        assert!(result.unwrap_err().to_string().contains("stop"));

        let failing = input("example", ())
            .after_action(|_, _| -> Result<Value> { Err("too late".into()) })
            .after_transaction(|_, result| match result {
                Err(error) => Ok(Value::from(error.to_string().contains("too late"))),
                Ok(_) => Err("expected an error".into()),
            });
        assert_eq!(ash::run_action(failing, ()).unwrap(), Value::from(true));
    }

    #[test]
    fn actions_without_a_result() {
        assert_eq!(run("nothing", ()).unwrap(), Value::Nil);
    }
}

#[test]
fn debug_output_hides_sensitive_arguments() {
    let input = map! { name: "zach", password: "hunter2" };
    let input = ActionInput::for_action(Post, "log_in", input, opts! { tenant: "org" });
    assert_eq!(
        format!("{input:?}"),
        "#Ash.ActionInput<resource: ActionInputTest.Post, action: :log_in, tenant: \"org\", \
         arguments: %{name: \"zach\", password: \"**redacted**\"}, valid?: true>"
    );
}
