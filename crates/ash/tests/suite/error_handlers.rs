//! The error handlers of creates, updates and destroys.

use ash::changeset::{ManageOpts, ManageType};
use ash::prelude::*;

domain! {
    pub TestDomain, name: "ErrorHandlersTest.Domain", validate_config_inclusion?: false;
    resources { allow_unregistered? true }
}

fn handle(error: AshError) -> Vec<AshError> {
    match error.get_message() {
        Some("ignored") => vec![],
        Some("split") => vec!["one".into(), "two".into()],
        _ => {
            let field = error.get_field().map(|field| format!("{field} ")).unwrap_or_default();
            let text = error.get_message().unwrap_or("is missing").to_owned();
            vec![AshError::invalid_changes(&[], format!("handled: {field}{text}"))]
        }
    }
}
resource! {
    pub Post, name: "ErrorHandlersTest.Post", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept [:title]
        defaults [:read]
        create :create { primary? true  error_handler |_subject, error| handle(error) }
        update :update {
            primary? true
            require_atomic? false
            error_handler |_subject, error| handle(error)
        }
        update :update_atomic { error_handler |_subject, error| handle(error) }
        destroy :destroy {
            primary? true
            require_atomic? false
            error_handler |_subject, error| handle(error)
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true, constraints: [max_length: 5]
    }
    relationships { has_many :comments, Comment }
}
resource! {
    pub Comment, name: "ErrorHandlersTest.Comment", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :body, :string, allow_nil?: false, public?: true
    }
    relationships { belongs_to :post, Post }
}

/// The messages of the errors. Every one must have gone through the handler once.
#[track_caller]
fn messages<T: std::fmt::Debug>(result: Result<T>) -> Vec<String> {
    let error = result.expect_err("the action must fail");
    error.errors().iter().map(|error| error.message_text().trim().to_owned()).collect()
}
fn post() -> Record {
    ash::create_input(Post, map! { title: "a" }, ()).unwrap()
}

#[test]
fn invalid_input() {
    let expected = "handled: title is missing";
    assert_eq!(messages(ash::create_input(Post, map! {}, ())), [expected]);
    let long = map! { title: "far too long" };
    let text = "handled: title length must be less than or equal to %{max}";
    assert_eq!(messages(ash::create_input(Post, long.clone(), ())), [text]);
    assert_eq!(messages(ash::update_input(&post(), long.clone(), ())), [text]);
    let opts = opts! { action: "update_atomic" };
    assert_eq!(messages(ash::update_input(&post(), long, opts)), [text]);
}

#[test]
fn errors_of_hooks() {
    let cases: [(&str, &[&str]); 3] =
        [("no", &["handled: no"]), ("split", &["one", "two"]), ("ignored", &["unknown error: []"])];
    for (message, expected) in cases {
        let new = || Changeset::for_create(Post, "create", map! { title: "a" }, ());
        let results = [
            ash::create(new().before_action(move |c| c.add_error(message)), ()),
            ash::create(new().before_transaction(move |c| Ok(c.add_error(message))), ()),
            ash::create(new().before_transaction(move |_| Err(message.into())), ()),
            ash::create(new().after_action(move |_, _| Err::<Record, _>(message.into())), ()),
            ash::create(new().before_action(move |c| c.set_result(Err(message.into()))), ()),
            ash::update(
                Changeset::for_update(post(), "update", map! { title: "b" }, ())
                    .before_action(move |changeset| changeset.add_error(message)),
                (),
            ),
            ash::destroy(
                Changeset::for_destroy(post(), "destroy", (), ())
                    .before_action(move |changeset| changeset.add_error(message)),
                (),
            )
            .map(|_| post()),
        ];
        for (index, result) in results.into_iter().enumerate() {
            assert_eq!(messages(result), expected, "{index}");
        }
    }
}

#[test]
fn errors_of_other_actions() {
    let create = ManageOpts::of_type(ManageType::Create);
    let changeset = Changeset::for_create(Post, "create", map! { title: "a" }, ())
        .manage_relationship("comments", list![map! {}], create);
    assert_eq!(messages(ash::create(changeset, ())), ["handled: body is missing"]);

    // Every action has its own handler.
    let changeset = Changeset::for_create(Post, "create", map! { title: "a" }, ())
        .after_action(|_, record| ash::create_input(Post, map! {}, ()).map(|_| record));
    assert_eq!(messages(ash::create(changeset, ())), ["handled: handled: title is missing"]);
}
