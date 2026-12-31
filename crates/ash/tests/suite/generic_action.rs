//! Tests for generic actions: their input, hooks, results and what is loaded on them.

use crate::support::{assert_error, id, see, seen};
use ash::changeset::{AfterAction, BeforeAction};
use ash::notifier::Notification;
use ash::policy::{FilterCheck, PolicyState};
use ash::prelude::*;
use ash::resource::action_impl::ActionResult;

domain! { pub GenericDomain; resources { allow_unregistered? true } }

ash::new_type! {
    pub GenericBookStruct, subtype_of: :struct, constraints: [instance_of: GenericBook]
}
resource! {
    pub GenericAuthor, domain: GenericDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    relationships { has_many :posts, GenericPost, destination_attribute: :author_id, public?: true }
}
fn greet(input: &ActionInput) -> Result<String> {
    Ok(format!("Hello {}", input.get_argument("name")))
}
fn message(input: &ActionInput) -> Result<String> {
    Ok(format!("Processed: {}", input.get_argument("message")))
}
fn notification(from: &str) -> Notification {
    Notification { metadata: map! { from: from }, ..Notification::new(GenericPost::resource()) }
}
resource! {
    pub GenericPost, domain: GenericDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, create: :*]
        action :hello, :string {
            argument :name, :string, allow_nil?: false
            run |input, _| greet(input)
        }
        action :hello_with_default, :string {
            argument :name, :string, allow_nil?: false, default: "default"
            run |input, _| greet(input)
        }
        action :with_preparation, :string {
            argument :name, :string, allow_nil?: false
            run |input, _| greet(input)
        }
        action :typed_with_value, :integer { run |_, _| Ok(100) }
        action :typed_without_value, :integer { run |_, _| Ok(()) }
        action :untyped_without_value { run |_, _| Ok(()) }
        action :untyped_with_value { run |_, _| Ok("unexpected") }
        action :returns_context, :string {
            run |input, _| Ok(input.context.get_atom("thing").cloned())
        }
        action :with_validation, :integer {
            argument :value, :integer, allow_nil?: false
            validate compare(:value, greater_than: 10)
            run |input, _| Ok(input.get_argument("value"))
        }
        action :with_everything, :string {
            argument :text, :string, allow_nil?: false
            prepare |input, _| {
                let text = format!("prepared_{}", input.get_argument("text"));
                input.set_argument("text", text)
            }
            validate match(:text, "test")
            run |input, _| Ok(input.get_argument("text"))
        }
        action :with_hooks, :string {
            argument :message, :string, allow_nil?: false
            run |input, _| message(input)
        }
        action :with_transaction, :string {
            argument :message, :string, allow_nil?: false
            transaction? true
            run |input, _| message(input)
        }
        action :with_notifications, :string {
            run |_, _| Ok(ActionResult {
                value: "done".into(),
                notifications: vec![notification("run")],
            })
        }
        action :fail_unless_retried, :string {
            argument :message, :string, allow_nil?: false
            run |input, _| if input.get_argument("message") == "retry".into() {
                Ok("success after retry")
            } else {
                Err("first attempt failed".into())
            }
        }
        action :return_post_with_author, :struct {
            constraints instance_of: GenericPost
            run |_, _| {
                let trusted = opts! { authorize: false };
                let input = map! { name: "Author" };
                let author = ash::create_input(GenericAuthor::resource(), input, trusted.clone())?;
                let input = map! { title: "Post1", author_id: author.value("id") };
                ash::create_input(GenericPost::resource(), input, trusted)
            }
        }
        action :return_nil_post, :struct {
            constraints instance_of: GenericPost
            allow_nil? true
            run |_, _| Ok(Value::Nil)
        }
        action :return_nil_post_not_allowed, :struct {
            constraints instance_of: GenericPost
            run |_, _| Ok(Value::Nil)
        }
        action :return_union_post, :union {
            constraints types: [post: [type: :struct, constraints: [instance_of: GenericPost]]]
            run |_, _| {
                let input = map! { title: "Post1" };
                let opts = opts! { authorize: false };
                let post = ash::create_input(GenericPost::resource(), input, opts)?;
                Ok(Value::union("post", post))
            }
        }
    }
    preparations {
        prepare |input: ActionInput, _| {
            if input.action.as_ref().is_some_and(|action| action.name == "with_preparation") {
                let name = input.get_argument("name").to_string().to_uppercase();
                input.set_argument("name", name)
            } else {
                input
            }
        } { on [:action] }
    }
    validations {
        validate argument_does_not_equal(:value, 13), on: [:action], message: "unlucky"
    }
    attributes { uuid_primary_key :id  attribute :title, :string, allow_nil?: false, public?: true }
    code_interface { define :returns_context }
    policies {
        policy action(:hello) {
            authorize_if matches("is one of the twins", |_, state| {
                let input = state.action_input().unwrap();
                ["fred", "george"].map(Value::from).contains(&input.get_argument("name"))
            })
        }
        policy always() { authorize_if always() }
    }
    relationships { belongs_to :author, GenericAuthor, public?: true }
}
resource! {
    pub GenericLibrary, domain: GenericDomain, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, create: :*]
        action :get_book, :struct {
            constraints instance_of: GenericBook
            run |_, _| ash::read_first(GenericBook::query(), ())
        }
        action :list_books, {:array, :struct} {
            constraints items: [instance_of: GenericBook]
            run |_, _| Ok(ash::read(GenericBook::query(), ())?.into_records())
        }
        action :get_book_struct, GenericBookStruct {
            run |_, _| ash::read_first(GenericBook::query(), ())
        }
        action :list_book_structs, {:array, GenericBookStruct} {
            run |_, _| Ok(ash::read(GenericBook::query(), ())?.into_records())
        }
        action :get_book_title, :string {
            run |_, _| Ok(ash::read_first(GenericBook::query(), ())?.unwrap().value("title"))
        }
    }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
}
resource! {
    pub GenericBook, domain: GenericDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
    calculations { calculate :shouted_title, :string, expr(title <> "!"), public?: true }
    relationships { belongs_to :library, GenericLibrary, public?: true }
}

fn input(action: &str, args: Map) -> ActionInput {
    ActionInput::for_action(GenericPost::resource(), action, args, ())
}
fn hooked(message: &str) -> ActionInput {
    input("with_hooks", map! { message: message })
}
fn run(input: ActionInput) -> Result<Value> {
    ash::run_action(input, ())
}
/// Puts something in front of the message.
fn prefix(prefix: &str, input: ActionInput) -> ActionInput {
    let message = format!("{prefix}{}", input.get_argument("message"));
    input.set_argument("message", message)
}
fn suffix(result: Value, suffix: &str) -> Value {
    format!("{result}{suffix}").into()
}

mod input_and_results {
    use super::*;

    #[test]
    fn arguments() {
        assert_eq!(run(input("hello", map! { name: "fred" })).unwrap(), "Hello fred".into());
        for args in [map! { name: map! { a: 10 } }, map! { name: "fred", one: 1 }] {
            assert_eq!(run(input("hello", args)).unwrap_err().class(), ErrorClass::Invalid);
        }
        let with_default = |args: Map| run(input("hello_with_default", args));
        assert_eq!(with_default(map! {}).unwrap(), "Hello default".into());
        for name in [Value::Nil, "".into()] {
            let error = with_default(map! { name: name }).unwrap_err();
            assert_eq!(error.errors()[0].kind(), ErrorKind::Required);
        }
    }

    #[test]
    fn return_values() {
        assert_eq!(run(input("typed_with_value", map! {})).unwrap(), 100.into());
        assert!(run(input("untyped_without_value", map! {})).unwrap().is_nil());
        let error = run(input("untyped_with_value", map! {}));
        let error = assert_error(error, "Expected :ok or {:error, error}");
        assert_eq!(error.class(), ErrorClass::Framework);
        for action in ["typed_without_value", "return_nil_post_not_allowed"] {
            let error = assert_error(run(input(action, map! {})), "returned nil, but allow_nil?");
            assert_eq!(error.class(), ErrorClass::Framework);
        }
        let opts = opts! { context: map! { thing: "thing" } };
        assert_eq!(GenericPost::returns_context((), opts).unwrap(), "thing".into());
    }

    #[test]
    fn authorization() {
        let run = |name: &str| {
            ash::run_action(input("hello", map! { name: name }), opts! { authorize: true })
        };
        assert_eq!(run("fred").unwrap(), "Hello fred".into());
        assert_eq!(run("mike").unwrap_err().class(), ErrorClass::Forbidden);
    }

    #[test]
    fn preparations_and_validations() {
        let prepared = input("with_preparation", map! { name: "world" });
        assert_eq!(prepared.get_argument("name"), "WORLD".into());
        assert_eq!(run(prepared).unwrap(), "Hello WORLD".into());
        assert_eq!(run(input("with_validation", map! { value: 15 })).unwrap(), 15.into());
        let invalid = input("with_validation", map! { value: 5 })
            .before_action(|input| input.set_argument("value", 999));
        assert_error(run(invalid), "must be greater than 10");
        // The one of the resource also applies, but not to actions without the argument.
        assert_error(run(input("with_validation", map! { value: 13 })), "unlucky");
        assert!(input("with_hooks", map! { message: "a" }).valid);
        let both = |text: &str| run(input("with_everything", map! { text: text }));
        assert_eq!(both("test_value").unwrap(), "prepared_test_value".into());
        assert_eq!(both("something else").unwrap_err().class(), ErrorClass::Invalid);
    }
}

mod hooks {
    use super::*;

    #[test]
    fn around_the_action() {
        let twice = hooked("test")
            .before_action(|input| prefix("first_", input))
            .before_action(|input| prefix("second_", input))
            .after_action(|_, result: Value| Ok(suffix(result, "_first")))
            .after_action(|_, result: Value| Ok(suffix(result, "_second")));
        assert_eq!(run(twice).unwrap(), "Processed: second_first_test_first_second".into());
        let untyped = input("untyped_without_value", map! {}).after_action(|_, result: Value| {
            assert!(result.is_nil());
            Ok(Value::Nil)
        });
        assert!(run(untyped).unwrap().is_nil());

        let prepared = input("with_preparation", map! { name: "test" })
            .before_action(|input| {
                let name = format!("prefix_{}", input.get_argument("name"));
                input.set_argument("name", name)
            })
            .after_action(|_, result: Value| Ok(suffix(result, "_suffix")));
        assert_eq!(run(prepared).unwrap(), "Hello prefix_TEST_suffix".into());
    }

    #[test]
    fn can_fail() {
        seen();
        let input = hooked("test")
            .before_action(|input| input.add_error("custom error"))
            .after_action(|_, result: Value| {
                see("after action");
                Ok(result)
            });
        let error = assert_error(run(input), "custom error");
        assert_eq!(error.class(), ErrorClass::Invalid);
        assert_eq!(seen(), Vec::<String>::new());
        let input = hooked("test")
            .after_action(|_, _: Value| -> Result<Value> { Err("from after_action".into()) });
        let error = assert_error(run(input), "from after_action");
        assert_eq!(error.class(), ErrorClass::Unknown);
    }

    #[test]
    fn around_the_transaction() {
        let after = |text: &'static str| {
            move |_: &ActionInput, result: Result<Value>| result.map(|value| suffix(value, text))
        };
        for action in ["with_transaction", "with_hooks"] {
            let input = super::input(action, map! { message: "test" })
                .before_transaction(|input| Ok(prefix("first_", input)))
                .before_transaction(|input| Ok(prefix("second_", input)))
                .before_action(|input| prefix("third_", input))
                .after_action(|_, result: Value| Ok(suffix(result, "_1")))
                .after_transaction(after("_2"))
                .after_transaction(after("_3"))
                .around_transaction(|input, run| {
                    run(input).map(|result| format!("wrapped {result}").into())
                });
            let expected = "wrapped Processed: third_second_first_test_1_2_3";
            assert_eq!(super::run(input).unwrap(), expected.into(), "{action}");
        }

        seen();
        let untyped = input("untyped_without_value", map! {})
            .after_transaction(|_, result| {
                see(format!("after {:?}", result.as_ref().unwrap()));
                result
            })
            .around_transaction(|input, run| {
                let result = run(input);
                see("around");
                result
            });
        assert!(run(untyped).unwrap().is_nil());
        assert_eq!(seen(), ["after nil", "around"]);
    }

    #[test]
    fn around_transactions_that_fail() {
        let failing = input("with_transaction", map! { message: "test" })
            .before_transaction(|_| Err("not now".into()));
        assert_error(run(failing), "not now");

        seen();
        let failing = input("fail_unless_retried", map! { message: "test" }).after_transaction(
            |_, result| {
                see(format!("failed: {}", result.is_err()));
                result
            },
        );
        assert_error(run(failing), "first attempt failed");
        assert_eq!(seen(), ["failed: true"]);
        let retried = input("fail_unless_retried", map! { message: "test" }).around_transaction(
            |input, run| {
                run(input.clone()).or_else(|_| run(input.set_argument("message", "retry")))
            },
        );
        assert_eq!(run(retried).unwrap(), "success after retry".into());
    }

    #[test]
    fn add_notifications() {
        let input = input("with_notifications", map! {})
            .before_action(|input| {
                BeforeAction::with_notifications(input, vec![notification("before")])
            })
            .after_action(|_, result: Value| {
                Ok(AfterAction::with_notifications(result, vec![notification("after")]))
            });
        assert_eq!(run(input).unwrap(), "done".into());
    }
}

mod loads {
    use super::*;

    #[test]
    fn on_the_result() {
        let load = || LoadStatement::from("author");
        let action = "return_post_with_author";
        let input = || input(action, map! {});
        let with_opts =
            ActionInput::for_action(GenericPost::resource(), action, (), opts! { load: load() });
        for result in [
            run(with_opts),
            run(input().load("author")),
            ash::run_action(input(), opts! { load: load() }),
        ] {
            assert_eq!(result.unwrap().field("author").field("name"), "Author".into());
        }
        assert!(run(input()).unwrap().field("author").is_not_loaded());
        let nil = super::input("return_nil_post", map! {});
        assert!(run(nil.clone()).unwrap().is_nil());
        assert!(run(nil.load("author")).unwrap().is_nil());
        let post = run(super::input("return_union_post", map! {})).unwrap();
        assert_eq!(post.field("value").field("title"), "Post1".into());
        let failing = super::input("fail_unless_retried", map! { message: "test" });
        let error = ash::run_action(failing, opts! { load: load() });
        assert_eq!(assert_error(error, "first attempt failed").class(), ErrorClass::Unknown);
    }

    #[test]
    fn invalid_ones() {
        let input = input("return_post_with_author", map! {}).load("unreal");
        assert_eq!(input.errors[0].kind(), ErrorKind::InvalidLoad);
        let library = GenericLibrary::resource();
        let opts = || opts! { load: LoadStatement::from("unreal") };
        let input = ActionInput::for_action(library, "get_book", (), opts());
        assert_eq!(input.errors[0].kind(), ErrorKind::InvalidLoad);
        let input = ActionInput::for_action(library, "list_books", (), ());
        let error = ash::run_action(input, opts()).unwrap_err();
        assert_eq!(error.errors()[0].kind(), ErrorKind::InvalidLoad);
    }

    #[test]
    fn on_other_resources() {
        let library = GenericLibrary::resource();
        let central = ash::create_input(library, map! { name: "Central" }, ()).unwrap();
        let book = map! { title: "dune", library_id: id(&central) };
        ash::create_input(GenericBook::resource(), book, ()).unwrap();
        for action in ["get_book", "list_books", "get_book_struct", "list_book_structs"] {
            let load = || opts! { load: LoadStatement::from(["shouted_title", "library"]) };
            let input = |opts: Opts| ActionInput::for_action(library, action, (), opts);
            for result in [run(input(load())), ash::run_action(input(opts! {}), load())] {
                let result = result.unwrap();
                let book = result.as_list().map_or(result.clone(), |books| books[0].clone());
                assert_eq!(book.field("shouted_title"), "dune!".into(), "{action}");
                assert_eq!(book.field("library").field("name"), "Central".into(), "{action}");
            }
        }
        // Nothing can be loaded on text, so the load is about the resource itself.
        let title = |load: &str| {
            let opts = opts! { load: LoadStatement::from(load) };
            run(ActionInput::for_action(library, "get_book_title", (), opts))
        };
        assert_eq!(title("name").unwrap(), "dune".into());
        let error = title("shouted_title").unwrap_err();
        assert_eq!(error.errors()[0].kind(), ErrorKind::InvalidLoad);
    }

    #[test]
    fn loading() {
        let input = input("return_post_with_author", map! {});
        assert!(!input.loading(&["author"]));
        let author = input.clone().load("author");
        assert!(author.loading(&["author"]) && !author.loading(&["author", "posts"]));
        assert!(input.load(("author", "posts")).loading(&["author", "posts"]));
    }
}

/// Error handlers get errors in the input, and of the action.
mod error_handlers {
    use super::*;

    resource! {
        pub GenericHandled, domain: GenericDomain, data_layer: Ets;
        ets { private? true }
        actions {
            action :handled, :string {
                argument :name, :string, allow_nil?: false
                error_handler |_, _| vec!["handled".into()]
                run |input, _| Ok(input.get_argument("name"))
            }
            action :ignored, :string {
                argument :name, :string, allow_nil?: false
                error_handler |_, _| vec![]
                run |input, _| Ok(input.get_argument("name"))
            }
            action :failing, :string {
                error_handler |_, error| vec![format!("handled {}", error.message_text()).into()]
                run |_, _| -> Result<Value> { Err("from the action".into()) }
            }
        }
        attributes { uuid_primary_key :id }
    }

    #[test]
    fn replace_errors() {
        let input =
            |action: &str| ActionInput::for_action(GenericHandled::resource(), action, (), ());
        assert_error(run(input("handled")), "handled");
        let error = assert_error(run(input("failing")), "handled");
        assert!(error.to_string().contains("from the action"), "{error}");
        let ignored = input("ignored");
        assert!(!ignored.valid && ignored.errors.is_empty());
    }
}

/// Field policies apply to records that an action returns.
mod field_policies {
    use super::*;

    const OWNER: &str = "11111111-1111-1111-1111-111111111111";
    const STRANGER: &str = "22222222-2222-2222-2222-222222222222";
    const APPROVER: &str = "33333333-3333-3333-3333-333333333333";

    resource! {
        pub GenericApprover, domain: GenericDomain, data_layer: Ets;
        ets { private? true }
        actions { default_accept :*  defaults [:read, create: :*] }
        attributes {
            uuid_primary_key :id
            attribute :report_id, :uuid, allow_nil?: false, public?: true
            attribute :approver_id, :uuid, allow_nil?: false, public?: true
        }
    }
    fn first(resource: Resource) -> Result<Option<Record>> {
        ash::read_first(resource, opts! { authorize: false })
    }
    fn all(resource: Resource) -> Result<Vec<Record>> {
        Ok(ash::read(resource, opts! { authorize: false })?.into_records())
    }
    resource! {
        pub GenericReport, domain: GenericDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        actions {
            default_accept :*
            defaults [:read, create: :*]
            action :latest, :struct {
                constraints instance_of: GenericReport
                run |_, _| first(GenericReport::resource())
            }
            action :all, {:array, :struct} {
                constraints items: [instance_of: GenericReport]
                run |_, _| all(GenericReport::resource())
            }
        }
        attributes {
            uuid_primary_key :id
            attribute :title, :string, allow_nil?: false, public?: true
            attribute :admin_note, :string, public?: true
            attribute :private_note, :string, public?: true
            attribute :approval_note, :string, public?: true
            attribute :owner_id, :uuid, public?: true
        }
        relationships {
            has_many :approvers, GenericApprover, destination_attribute: :report_id, public?: true
        }
        policies { policy always() { authorize_if always() } }
        field_policies {
            field_policy :admin_note { authorize_if actor_attribute_equals(:admin, true) }
            field_policy :private_note { authorize_if expr(^actor(:id) == owner_id) }
            field_policy :approval_note {
                authorize_if expr(exists(approvers, approver_id == ^actor(:id)))
            }
            field_policy :* { authorize_if always() }
        }
    }

    fn setup() {
        let input = map! {
            title: "Q1", admin_note: "secret", private_note: "owner-only",
            approval_note: "approver-only", owner_id: OWNER,
        };
        let opts = opts! { authorize: false };
        let report = ash::create_input(GenericReport::resource(), input, opts).unwrap();
        let input = map! { report_id: id(&report), approver_id: APPROVER };
        ash::create_input(GenericApprover::resource(), input, ()).unwrap();
    }

    #[test]
    fn hide_fields_whatever_is_loaded() {
        setup();
        let admin = map! { admin: true };
        for (actor, field, value) in [
            (map! { admin: false }, "admin_note", None),
            (admin, "admin_note", Some("secret")),
            (map! { id: OWNER }, "private_note", Some("owner-only")),
            (map! { id: STRANGER }, "private_note", None),
            (map! { id: APPROVER }, "approval_note", Some("approver-only")),
            (map! { id: STRANGER }, "approval_note", None),
        ] {
            for load in [LoadStatement::new(), "title".into(), field.into()] {
                for action in ["latest", "all"] {
                    let opts = opts! { actor: actor.clone() };
                    let resource = GenericReport::resource();
                    let given = ActionInput::for_action(
                        resource,
                        action,
                        (),
                        opts.clone().load(load.clone()),
                    );
                    let late = ActionInput::for_action(resource, action, (), opts.clone());
                    for result in [run(given), ash::run_action(late, opts.load(load.clone()))] {
                        let result = result.unwrap();
                        let report = result.as_list().map_or(result.clone(), |all| all[0].clone());
                        assert_eq!(report.field("title"), "Q1".into());
                        match value {
                            Some(value) => assert_eq!(report.field(field), value.into()),
                            None => assert!(report.field(field).is_forbidden_field(), "{field}"),
                        }
                    }
                }
            }
        }
    }

    resource! {
        pub GenericHidden, domain: GenericDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        actions {
            defaults [:read, create: [:title, :internal_code]]
            action :latest, :struct {
                constraints instance_of: GenericHidden
                run |_, _| first(GenericHidden::resource())
            }
            action :all, {:array, :struct} {
                constraints items: [instance_of: GenericHidden]
                run |_, _| all(GenericHidden::resource())
            }
        }
        attributes {
            uuid_primary_key :id
            attribute :title, :string, public?: true
            attribute :internal_code, :string
        }
        policies { policy always() { authorize_if always() } }
        field_policies {
            private_fields :hide
            field_policy :title { authorize_if always() }
        }
    }

    #[test]
    fn hide_private_fields() {
        let resource = GenericHidden::resource();
        let input = map! { title: "Q1", internal_code: "X-42" };
        ash::create_input(resource, input, opts! { authorize: false }).unwrap();
        let opts = || opts! { actor: map! { admin: false } };
        assert!(ash::read(resource, opts()).unwrap()[0]["internal_code"].is_forbidden_field());
        let run = |action| run(ActionInput::for_action(resource, action, (), opts())).unwrap();
        for report in [run("latest"), run("all").as_list().unwrap()[0].clone()] {
            assert_eq!(report.field("title"), "Q1".into());
            assert!(report.field("internal_code").is_forbidden_field());
        }
    }

    /// Looks at the shared context.
    struct SharedRole;
    impl FilterCheck for SharedRole {
        fn describe(&self) -> Option<String> {
            Some("role in the shared context is admin".into())
        }
        fn filter(&self, _: &Value, state: &PolicyState) -> Result<Expr> {
            let shared = state
                .subject()
                .unwrap()
                .as_ref()
                .context()
                .get_atom("shared")
                .cloned()
                .unwrap_or_default();
            Ok((shared.field("role") == "admin".into()).into())
        }
    }
    resource! {
        pub GenericShared, domain: GenericDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        actions {
            defaults [:read, create: [:title, :checked, :templated, :computed, :internal]]
            action :latest, :struct {
                constraints instance_of: GenericShared
                run |_, _| first(GenericShared::resource())
            }
            action :all, {:array, :struct} {
                constraints items: [instance_of: GenericShared]
                run |_, _| all(GenericShared::resource())
            }
        }
        attributes {
            uuid_primary_key :id
            attribute :title, :string, public?: true
            attribute :checked, :string, public?: true
            attribute :templated, :string, public?: true
            attribute :computed, :string, public?: true
            attribute :internal, :string
        }
        calculations {
            calculate :title_matches_context?, :boolean,
                expr(title == ^context([:shared, :title])), public?: true
            calculate :itself, :struct, |records, _| {
                Ok(records.iter().map(|record| record.clone().into()).collect())
            }, public?: true, constraints: [instance_of: GenericShared]
            calculate :itself_in_list, {:array, :struct}, |records, _| {
                Ok(records.iter().map(|record| list![record.clone()]).collect())
            }, public?: true, constraints: [items: [instance_of: GenericShared]]
        }
        policies { policy always() { authorize_if always() } }
        field_policies {
            private_fields :include
            field_policy [:checked, :internal] { authorize_if SharedRole }
            field_policy :templated { authorize_if expr(title == ^context([:shared, :title])) }
            field_policy :computed { authorize_if expr(title_matches_context?) }
            field_policy :* { authorize_if always() }
        }
    }

    #[test]
    fn use_the_shared_context() {
        let resource = GenericShared::resource();
        let secret = "secret";
        let input = map! {
            title: "Q1", checked: secret, templated: secret, computed: secret, internal: secret,
        };
        ash::create_input(resource, input, opts! { authorize: false }).unwrap();
        let fields = ["checked", "templated", "computed", "internal"];
        let visible =
            |record: &Value| fields.iter().filter(|f| record.field(**f) == secret.into()).count();
        let latest = ActionInput::for_action(resource, "latest", (), opts! { authorize: true });
        assert_eq!(visible(&run(latest).unwrap()), 0);
        for (role, title, expected) in [("admin", "Q1", 4), ("guest", "Q2", 0)] {
            let context = map! { shared: map! { role: role, title: title } };
            let opts = || opts! { context: context.clone(), authorize: true };
            let load = LoadStatement::from(["itself", "itself_in_list"]);
            let records = ash::read(resource, opts().load(load)).unwrap();
            assert_eq!(visible(&records[0].clone().into()), expected);
            assert_eq!(visible(&records[0]["itself"]), expected);
            assert_eq!(visible(&records[0]["itself_in_list"].as_list().unwrap()[0]), expected);

            let load = LoadStatement::from(["checked", "title_matches_context?"]);
            for load in [LoadStatement::new(), load] {
                for action in ["latest", "all"] {
                    let input =
                        ActionInput::for_action(resource, action, (), opts().load(load.clone()));
                    let result = run(input).unwrap();
                    let record = result.as_list().map_or(result.clone(), |all| all[0].clone());
                    assert_eq!(visible(&record), expected, "{action}");
                    if !load.is_empty() {
                        let matches = record.field("title_matches_context?");
                        assert_eq!(matches, (expected > 0).into());
                    }
                }
            }
        }
    }
}

typed_struct! {
    pub ReturnedTotals {
        field :count, :integer, allow_nil?: false
        field :label, :string
    }
}
resource! {
    pub Returning, domain: GenericDomain, data_layer: Ets;
    ets { private? true }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    actions {
        defaults [:read, create: :*]
        action :number, :integer {
            argument :value, :term
            constraints [min: 1]
            run |input, _| Ok(input.get_argument("value"))
        }
        action :numbers, {:array, :integer} {
            argument :value, :term
            run |input, _| Ok(input.get_argument("value"))
        }
        action :shape, :map {
            argument :value, :term
            constraints [fields: [
                count: [type: :integer, allow_nil?: false],
                inner: [type: :map, constraints: [fields: [name: [type: :string]]]],
            ]]
            run |input, _| Ok(input.get_argument("value"))
        }
        action :totals, ReturnedTotals {
            argument :value, :term
            run |input, _| Ok(input.get_argument("value"))
        }
        action :anything, :term { argument :value, :term  run |input, _| Ok(input.get_argument("value")) }
        action :hooked, :string {
            run |_, _| Ok("right")
            prepare after_action(|_, _, _| Ok(Value::from(5)))
        }
        action :saves_first, :integer {
            transaction? true
            run |_, _| {
                let new = Changeset::for_create(Returning, "create", map! { name: "kept" }, ());
                ash::create(new, ())?;
                Ok("done")
            }
        }
    }
}

#[test]
fn what_an_action_returns_is_what_it_says() {
    let run = |action: &str, value: Value| {
        let input = ActionInput::for_action(Returning, action, map! { value: value }, ());
        ash::run_action(input, ())
    };
    let wrong = |action: &str, value: Value, problem: &str| {
        let error = assert_error(run(action, value), problem);
        assert!(error.has_kind(ErrorKind::InvalidReturnType), "{error}");
        assert!(
            error.to_string().contains(&format!("Returning.{action} did not return what it says"))
        );
        // The value can be a secret.
        assert!(!error.to_string().contains("s3cret"), "{error}");
    };
    assert_eq!(run("number", 3.into()).unwrap(), 3.into());
    wrong("number", "s3cret".into(), "expected Ash.Type.Integer, got a value of the kind string");
    wrong("number", 0.into(), "must be greater than or equal to 1");
    run("numbers", list![1, 2]).unwrap();
    wrong("numbers", list![1, "s3cret"], "at [1], expected Ash.Type.Integer");
    wrong("numbers", 1.into(), "expected {:array, Ash.Type.Integer}");
    run("shape", map! { count: 1, inner: map! { name: "a" }, more: true }.into()).unwrap();
    wrong("shape", map! { inner: map! {} }.into(), "the field `count` is missing");
    let inner = map! { count: 1, inner: map! { name: 5 } };
    wrong(
        "shape",
        inner.into(),
        "in the field `inner`, in the field `name`, expected Ash.Type.String",
    );
    let totals = |count: Value| ReturnedTotals::new(map! { count: count }).map(Value::from);
    run("totals", totals(2.into()).unwrap()).unwrap();
    wrong("totals", map! { count: 2 }.into(), "got a value of the kind map");
    run("anything", map! { a: 1 }.into()).unwrap();
}

#[test]
fn a_wrong_result_undoes_the_transaction_and_hooks_are_checked_too() {
    let input = |action: &str| ActionInput::for_action(Returning, action, (), ());
    let error = ash::run_action(input("hooked"), ()).unwrap_err();
    assert!(error.to_string().contains("got a value of the kind integer"), "{error}");
    let error = ash::run_action(input("saves_first"), ()).unwrap_err();
    assert!(error.has_kind(ErrorKind::InvalidReturnType), "{error}");
}
