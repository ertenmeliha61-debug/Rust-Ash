//! `documentation/topics/actions/generic-actions.md`, and the documentation of `ActionInput`

use super::*;
use crate::support::{see, seen};
use ash::changeset::{AfterAction, BeforeAction};
use ash::notifier::{Notification, Notifier};
use ash::resource::preparation::Preparation;
use ash::resource::validation::{SubjectKind, Validation};

struct Seen;
impl Notifier for Seen {
    fn notify(&self, notification: &Notification) {
        see(format!("notified {}", notification.metadata["at"]));
    }
}
struct SufficientFunds {
    field: &'static str,
}
impl Validation for SufficientFunds {
    fn supports(&self) -> Vec<SubjectKind> {
        vec![SubjectKind::ActionInput]
    }
    fn validate(&self, subject: SubjectRef<'_>, _: &Context) -> Result<()> {
        if subject.get_argument(self.field) > Value::decimal(100) {
            return Err(kw! { field: self.field, message: "insufficient funds" }.into());
        }
        Ok(())
    }
}
struct AuditAction;
impl Preparation for AuditAction {
    fn supports(&self) -> Vec<SubjectKind> {
        vec![SubjectKind::ActionInput]
    }
    fn prepare_input(&self, input: ActionInput, context: &Context) -> ActionInput {
        let (before, after) = (context.actor(), context.actor());
        input
            .before_action(move |input| {
                // Log the action attempt
                see(format!("{} by {before}", input.action.as_ref().unwrap().name));
                input
            })
            .after_action(move |_, result| {
                // Log successful completion
                see(format!("{result} by {after}"));
                Ok(result)
            })
    }
}

resource! {
    pub Post, domain: Guides, simple_notifiers: [Seen];

    attributes {
        uuid_primary_key :id
        attribute :name, :string
        attribute :email, :string
        attribute :age, :integer
    }
    code_interface {
        define :say_hello, args: [:name]
        define :schedule_job, args: [:job_name]
    }
    // Global preparations that apply to all generic actions
    preparations {
        prepare |input, _context| input.set_context(map! { tenant: "default" }), on: [:action]
    }
    actions {
        action :say_hello, :string {
            argument :name, :string, allow_nil?: false

            run |input, _| Ok(format!("Hello: {}", input.arguments["name"]))
        }
        action :schedule_job {
            argument :job_name, :string, allow_nil?: false
            run |_input, _| {
                // Schedule the job
                Ok(())
            }
        }
        action :priority, :integer {
            constraints [min: 1, max: 3]
            argument :status, :atom, constraints: [one_of: [:high, :medium, :low]]

            run |input, _| match input.arguments["status"].as_text() {
                Some("high") => Ok(3),
                Some("medium") => Ok(2),
                _ => Ok(1),
            }
        }
        action :get, :struct {
            constraints instance_of: Post
            run |_, _| Ok(Record::build(Post::resource(), map! { name: "fred" }))
        }
        action :list_resources, {:array, :struct} {
            constraints items: [instance_of: Post]
            run |_, _| Ok(vec![Record::build(Post::resource(), map! { name: "fred" })])
        }
        action :create_user, :struct {
            constraints instance_of: Post

            argument :name, :string, allow_nil?: false
            argument :email, :string, allow_nil?: false
            argument :age, :integer

            validate present([:name, :email])
            validate match(:email, r"@")
            validate compare(:age, greater_than: 13) {
                message "Must be at least 13 years old"
            }

            run |input, _| Ok(Record::build(Post::resource(), input.arguments.clone()))
        }
        action :transfer_funds, :boolean {
            argument :from_account, :string, allow_nil?: false
            argument :to_account, :string, allow_nil?: false
            argument :amount, :decimal, allow_nil?: false

            validate (SufficientFunds { field: "amount" })

            run |_input, _| Ok(true)
        }
        action :audit_log, :string {
            argument :action, :string, allow_nil?: false
            argument :details, :map, default: %{}

            prepare |input, context| {
                // Add actor information
                let details = map! { actor_id: context.actor().field("id") };
                let given = input.get_argument("details");
                let details = given.as_map().unwrap().clone().merge(details);
                input.set_argument("details", details)
            }
            run |input, _| {
                Ok(format!("{}: {:?}", input.arguments["action"], input.arguments["details"]))
            }
        }
        action :process_payment, :boolean {
            argument :amount, :decimal, allow_nil?: false
            argument :payment_method, :string, allow_nil?: false

            validate present([:amount, :payment_method])

            // Using a function
            prepare before_action(|input, _context| {
                see(format!("Processing payment of {}", input.arguments["amount"]));
                let method = input.arguments["payment_method"].to_string();
                if ["credit_card", "bank_transfer"].contains(&method.as_str()) {
                    input
                } else {
                    input.add_error("Invalid payment method")
                }
            })

            run |_input, _| { see("paid"); Ok(true) }
        }
        action :send_notification, :boolean {
            argument :message, :string, allow_nil?: false
            argument :recipient, :string, allow_nil?: false
            argument :urgent, :boolean, public?: false

            prepare after_action(|input, result, _context| {
                see(format!("Notification sent to {}", input.arguments["recipient"]));
                Ok(result)
            })
            run |_input, _| Ok(true)
        }
        action :sensitive_operation, :boolean {
            argument :data, :map, allow_nil?: false

            prepare AuditAction

            run |_input, _| Ok(true)
        }
        action :search_with_defaults, :map {
            argument :query, :string
            argument :filters, :map, default: %{}

            prepare build(arguments: %{filters: %{given: arg(:filters), active: true}})

            run |input, _| Ok(input.arguments["filters"].clone())
        }
        action :context, :map {
            argument :source, :string, default: "api"
            prepare set_context(|input| Ok(map! { source: input.get_argument("source") }))
            run |input, _| Ok(input.context.clone()) }
    }
}

fn run(action: &str, input: impl Into<Map>) -> Result<Value> {
    ash::run_action(ActionInput::for_action(Post, action, input, ()), ())
}

#[test]
fn calling() {
    let input = ActionInput::for_action(Post, "say_hello", map! { name: "Alice" }, ());
    assert_eq!(ash::run_action(input, ()).unwrap(), "Hello: Alice".into());
    assert_eq!(Post::say_hello("Alice", (), ()).unwrap(), "Hello: Alice".into());
    assert!(run("say_hello", ()).unwrap_err().has_kind(ErrorKind::Required));
    assert_eq!(run("schedule_job", map! { job_name: "x" }).unwrap(), Value::Nil);
    assert_eq!(Post::schedule_job("x", (), ()).unwrap(), Value::Nil);
}
#[test]
fn return_types() {
    assert_eq!(run("priority", map! { status: "medium" }).unwrap(), 2.into());
    assert!(run("priority", map! { status: "none" }).is_err());
    assert_eq!(run("get", ()).unwrap().field("name"), "fred".into());
    assert_eq!(run("list_resources", ()).unwrap().as_list().unwrap().len(), 1);
}
#[test]
fn validations() {
    let input = |email: &str, age: i64| map! { name: "a", email: email, age: age };
    let user = run("create_user", input("a@b", 14)).unwrap();
    assert_eq!((user.field("name"), user.field("age")), ("a".into(), 14.into()));
    assert!(run("create_user", input("a", 14)).is_err());
    let error = run("create_user", input("a@b", 13)).unwrap_err();
    assert!(error.to_string().contains("Must be at least 13 years old"), "{error}");
    assert!(run("create_user", map! { email: "a@b" }).is_err());

    let transfer = |amount: i64| {
        run("transfer_funds", map! { from_account: "a", to_account: "b", amount: amount })
    };
    assert_eq!(transfer(100).unwrap(), true.into());
    let error = transfer(101).unwrap_err();
    assert!(error.to_string().contains("insufficient funds"), "{error}");
}
#[test]
fn preparations() {
    let opts = opts! { actor: map! { id: 7 } };
    let input = map! { action: "delete", details: map! { reason: "old" } };
    let log = ash::run_action(ActionInput::for_action(Post, "audit_log", input, opts), ());
    assert_eq!(log.unwrap(), r#"delete: %{actor_id: 7, reason: "old"}"#.into());
    let context = run("context", ()).unwrap();
    assert_eq!(
        (context.field("tenant"), context.field("source")),
        ("default".into(), "api".into())
    );
    let filters = run("search_with_defaults", map! { filters: map! { a: 1 } }).unwrap();
    assert_eq!(filters, map! { given: map! { a: 1 }, active: true }.into());
}
#[test]
fn hooks() {
    let pay = |method: &str| run("process_payment", map! { amount: 5, payment_method: method });
    assert_eq!(pay("credit_card").unwrap(), true.into());
    assert_eq!(seen(), ["Processing payment of 5", "paid"]);
    let error = pay("cash").unwrap_err();
    assert!(error.to_string().contains("Invalid payment method"), "{error}");
    assert_eq!(seen(), ["Processing payment of 5"]);

    run("send_notification", map! { message: "Hello", recipient: "ada" }).unwrap();
    assert_eq!(seen(), ["Notification sent to ada"]);

    let input = map! { data: map! {} };
    let input = ActionInput::for_action(Post, "sensitive_operation", input, opts! { actor: "me" });
    ash::run_action(input, ()).unwrap();
    assert_eq!(seen(), ["sensitive_operation by me", "true by me"]);
}

mod order {
    use super::*;

    fn step(name: &'static str) -> impl Fn(ActionInput, &Context) -> ActionInput {
        move |input, _| {
            see(name);
            input
        }
    }
    resource! {
        pub Ordered, domain: Guides;
        preparations {
            prepare |input, _| step("global preparation")(input, &Context::default()), on: [:action]
        }
        // Global validations that apply to all generic actions
        validations {
            validate present(:actor) {
                message "Authentication required"
                on [:action]
            }
        }
        actions {
            action :my_action, :string {
                argument :actor, :string
                prepare |input, context| step("preparation")(input, context)
                validate |_, _| { see("validation"); Ok(()) }
                prepare after_action(|_, result, _| { see("after_action"); Ok(result) })
                prepare before_action(|input, _| { see("before_action"); input })
                run |_, _| { see("run"); Ok("done") }
            }
        }
    }

    #[test]
    fn of_execution() {
        let run = |input: Map| {
            ash::run_action(ActionInput::for_action(Ordered, "my_action", input, ()), ())
        };
        run(map! { actor: "me" }).unwrap();
        let expected = [
            "global preparation",
            "preparation",
            "validation",
            "before_action",
            "run",
            "after_action",
        ];
        assert_eq!(seen(), expected);
        let error = run(map! {}).unwrap_err();
        assert!(error.to_string().contains("Authentication required"), "{error}");
    }
}

/// `lib/ash/action_input.ex`
mod action_inputs {
    use super::*;

    resource! {
        pub User, domain: Guides;
        attributes { uuid_primary_key :id }
        calculations { calculate :score, :integer, expr(1) }
        relationships {
            has_many :friends, User { destination_attribute :friend_id }
            has_many :enemies, User { destination_attribute :enemy_id }
            belongs_to :friend, User
            belongs_to :enemy, User
        }
    }
    fn input() -> ActionInput {
        ActionInput::for_action(Post, "send_notification", map! { message: "Hello" }, ())
    }
    fn complete() -> ActionInput {
        let input = map! { message: "Hello", recipient: "ada" };
        ActionInput::for_action(Post, "send_notification", input, ())
    }

    #[test]
    fn arguments() {
        assert_eq!(input().action.unwrap().name, "send_notification");
        assert_eq!(input().get_argument("message"), "Hello".into());
        assert_eq!(input().get_argument("missing_arg"), Value::Nil);
        assert_eq!(input().fetch_argument("message"), Some("Hello".into()));
        assert_eq!(input().fetch_argument("missing_arg"), None);
        // Arguments can be accessed by string or atom key
        let params: Map = [(Value::from("message"), Value::from("hello"))].into_iter().collect();
        let input = ActionInput::for_action(Post, "send_notification", params, ());
        assert_eq!(input.get_argument("message"), "hello".into());

        assert_eq!(input.set_argument("message", "Hi").get_argument("message"), "Hi".into());
        assert!(!complete().set_argument("message", map! {}).valid);
        let private = complete().set_private_argument("urgent", true);
        assert_eq!(private.get_argument("urgent"), true.into());
        assert!(private.valid);
        assert!(!complete().set_private_argument("message", "value").valid);
    }
    #[test]
    fn context_and_tenant() {
        let input = ActionInput::new(Post)
            .set_context(map! { metadata: map! { version: 1 } })
            .set_context(map! { metadata: map! { trace_id: "abc123" } });
        assert_eq!(input.context["metadata"], map! { version: 1, trace_id: "abc123" }.into());
        assert_eq!(input.set_tenant("org_123").tenant, Some("org_123".into()));
    }
    #[test]
    fn loads() {
        let nested = load![friends: [enemies: [score]]];
        let input = ActionInput::new(User).load(nested);
        assert!(input.loading(&["friends", "enemies", "score"]));
        assert!(!input.loading(&["friends", "score"]));
        assert!(input.loading(&["friends"]));
        let input = ActionInput::new(User).load("friends").load("enemies");
        assert_eq!(input.load, load![friends, enemies]);
    }
    #[test]
    fn errors() {
        let path = [Value::atom("data"), Value::atom("format")];
        let input = complete().add_error_at("Invalid format", &path);
        assert!(!input.valid);
        assert_eq!(input.errors[0].path(), path);
        let input = complete().add_errors(vec!["Error 1".into(), "Error 2".into()]);
        assert_eq!(input.errors.len(), 2);
        let input = complete().add_error(kw! { field: "email", message: "is invalid" });
        assert_eq!(input.errors[0].get_field(), Some("email".into()));
    }
    #[test]
    fn hooks() {
        let too_long = |input: ActionInput| {
            if input.arguments["message"].to_string().len() > 100 {
                input.add_error("Message too long")
            } else {
                input
            }
        };
        let input = complete().set_argument("message", "x".repeat(101)).before_action(too_long);
        assert!(ash::run_action(input, ()).unwrap_err().to_string().contains("Message too long"));

        // Return notifications
        let notification = |at: &str| {
            let mut notification = Notification::new(Post::resource());
            notification.metadata = map! { at: at };
            notification
        };
        seen();
        let input = complete()
            .before_action(move |input| {
                BeforeAction::with_notifications(input, vec![notification("before")])
            })
            .after_action(move |_, result| {
                Ok(AfterAction::with_notifications(result, vec![notification("after")]))
            });
        assert_eq!(ash::run_action(input, ()).unwrap(), true.into());
        assert_eq!(seen(), ["Notification sent to ada", "notified before", "notified after"]);

        let failing = || {
            complete()
                .after_action(|_, _| Err::<Value, _>("Action failed with custom error".into()))
        };
        let error = ash::run_action(failing(), ()).unwrap_err();
        assert!(error.to_string().contains("Action failed with custom error"), "{error}");
        // Retry once
        seen();
        let input = failing()
            .before_transaction(|input| {
                see("before");
                Ok(input)
            })
            .around_transaction(|input, run| run(input.clone()).or_else(|_| run(input)))
            .after_transaction(|_, result| {
                see("after");
                result
            });
        ash::run_action(input, ()).unwrap_err();
        let attempt = ["before", "Notification sent to ada", "after"];
        assert_eq!(seen(), [attempt, attempt].concat());
        let input = failing().after_transaction(|_, _| Ok(false.into()));
        assert_eq!(ash::run_action(input, ()).unwrap(), false.into());

        // An error prevents that the action runs
        seen();
        let input = complete().before_transaction(|input| Ok(input.add_error("not now")));
        let error = ash::run_action(input, ()).unwrap_err();
        assert!(error.to_string().contains("not now"), "{error}");
        assert_eq!(seen(), [""; 0]);
    }
}
