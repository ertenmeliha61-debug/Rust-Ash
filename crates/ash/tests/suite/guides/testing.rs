//! `documentation/how-to/test-resources.livemd`, `documentation/topics/development/testing.md`,
//! `usage-rules/testing.md`, and the examples of `Ash.Test`

use super::*;
use ash::generator::{
    Gen, GeneratorOpts, action_input, changeset_generator, generate, generate_many, sequence,
};
use ash::policy::PolicyAuthorizer;
use ash::testing::{assert_has_error, assert_has_error_of, refute_has_error};
use ash::{assert_stripped_eq, assert_stripped_in, assert_stripped_ne, assert_stripped_not_in};
use std::sync::atomic::{AtomicU64, Ordering};

domain! {
    pub Tweets, validate_config_inclusion?: false;
    resources {
        resource Tweet {
            define :create_tweet, action: :create, args: [:text]
            define :update_tweet, action: :update, args: [:text]
            define :list_tweets, action: :read
        }
        resource User { define :create_user, action: :create }
    }
}
resource! {
    pub User, domain: Tweets, data_layer: Ets;
    ets { private? true }
    actions {
        defaults [:read, create: [:admin?]]
        create :register {
            accept [:email, :username]
            validate match(:email, r"^\S+@\S+$")
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :admin?, :boolean { allow_nil? false  default false }
        attribute :email, :string
        attribute :username, :string
    }
    identities {
        identity :unique_email, [:email], pre_check_with: Tweets
        identity :unique_username, [:username], pre_check_with: Tweets
    }
}
resource! {
    pub Tweet, domain: Tweets, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :text, :string {
            allow_nil? false
            constraints max_length: 144
            public? true
        }
        attribute :hidden?, :boolean {
            allow_nil? false
            default false
            public? true
        }
    }
    calculations { calculate :tweet_length, :integer, expr(string_length(text)) }
    relationships { belongs_to :user, User, allow_nil?: false }
    actions {
        defaults [:read, update: [:text]]
        create :create {
            primary? true
            accept [:text]
            change relate_actor(:user)
        }
    }
    policies {
        policy action_type(:read) {
            description "If a tweet is hidden, only the author can read it. Otherwise, anyone can."
            authorize_if relates_to_actor_via(:user)
            forbid_if expr(hidden? == true)
            authorize_if always()
        }
        policy action_type(:create) {
            description "Anyone can create a tweet"
            authorize_if always()
        }
        policy action_type(:update) {
            description "Only an admin or the user who tweeted can edit their tweet"
            authorize_if actor_attribute_equals(:admin?, true)
            authorize_if relates_to_actor_via(:user)
        }
    }
}

fn user(overrides: Map) -> Gen<Changeset> {
    changeset_generator(User, "create", GeneratorOpts::new().overrides(overrides))
}
fn tweet(overrides: Map, opts: Opts) -> Gen<Changeset> {
    changeset_generator(Tweet, "create", GeneratorOpts::new().overrides(overrides).opts(opts))
}
/// Splits generated input into what the code interface takes.
fn text_and_rest(mut input: Map) -> (Value, Map) {
    let text = input.remove_name("text").expect("the text is required");
    (text, input)
}

// Now if our action inputs are invalid when we think they should be valid, we will find out here.
#[test]
fn accepts_all_valid_input() {
    let user = generate(user(map! {})).unwrap();
    for input in action_input(Tweet, "create", map! {}).sample_many(25) {
        let (text, other_inputs) = text_and_rest(input);
        let opts = opts! { authorize: false, actor: &user };
        let changeset = Tweets::changeset_to_create_tweet(text, other_inputs, opts);
        assert!(changeset.valid, "{changeset:?}");
    }
}

// Same as the above, but actually call the action. This tests the underlying action implementation,
// not just initial validation.
#[test]
fn succeeds_on_all_valid_input() {
    let user = generate(user(map! {})).unwrap();
    for input in action_input(Tweet, "create", map! {}).sample_many(25) {
        let (text, other_inputs) = text_and_rest(input);
        Tweets::create_tweet(text, other_inputs, opts! { authorize: false, actor: &user }).unwrap();
    }
}

#[test]
fn can_tweet_some_specific_text() {
    let user = generate(user(map! {})).unwrap();
    for input in action_input(Tweet, "create", map! { text: "some specific text" }).sample_many(5) {
        let (text, other_inputs) = text_and_rest(input);
        let tweet = Tweets::create_tweet(text, other_inputs, opts! { actor: &user }).unwrap();
        assert_eq!(tweet["text"], "some specific text".into());
    }
}

#[test]
fn allows_a_user_to_update_their_own_tweet() {
    let user = generate(user(map! {})).unwrap();
    let tweet = generate(tweet(map! { text: "Hello world!" }, opts! { actor: &user })).unwrap();
    assert!(Tweets::can_update_tweet(&user, &tweet, "Goodbye world!", (), ()).unwrap());
    assert!(ash::can((&tweet, "update"), &user, ()).unwrap());
}

#[test]
fn does_not_allow_a_user_to_update_someone_elses_tweet() {
    let [user, user2] = &generate_many(user(map! { "admin?": false }), 2).unwrap()[..] else {
        panic!("two users")
    };
    let tweet = Tweets::create_tweet("Hello world!", (), opts! { actor: user }).unwrap();
    assert!(!Tweets::can_update_tweet(user2, &tweet, "Goodbye world!", (), ()).unwrap());
}

#[test]
fn allows_an_admin_user_to_update_someone_elses_tweet() {
    let admin = generate(user(map! { "admin?": true })).unwrap();
    let user = generate(user(map! {})).unwrap();
    let tweet = generate(tweet(map! {}, opts! { actor: user })).unwrap();
    assert!(Tweets::can_update_tweet(admin, &tweet, "Goodbye world!", (), ()).unwrap());
}

#[test]
fn text_length_calculation_computes_the_length_of_the_text() {
    let user = generate(user(map! {})).unwrap();
    let tweet = generate(tweet(map! { text: "Hello world!" }, opts! { actor: user })).unwrap();
    assert_eq!(ash::calculate(&tweet, "tweet_length", ()).unwrap(), 12.into());
    let opts = opts! { refs: map! { text: "Hello" } };
    assert_eq!(ash::calculate(Tweet, "tweet_length", opts).unwrap(), 5.into());
}

/// Unique in the whole program, unlike a `sequence`.
fn unique_integer() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}
fn registered(overrides: Map) -> Gen<Changeset> {
    let opts = GeneratorOpts::new()
        .defaults(map! {
            email: Gen::repeatedly(|| format!("user-{}@example.com", unique_integer()).into()),
            username: sequence("username", |i| format!("user_{i}")),
        })
        .overrides(overrides);
    changeset_generator(User, "register", opts)
}

#[test]
fn identities_need_unique_values() {
    let users = generate_many(registered(map! {}), 10).unwrap();
    let mut emails: Vec<&Value> = users.iter().map(|user| &user["email"]).collect();
    emails.sort();
    emails.dedup();
    assert_eq!(emails.len(), 10);
    generate(registered(map! { email: "same@example.com" })).unwrap();
    let error = generate(registered(map! { email: "same@example.com" })).unwrap_err();
    assert_has_error(&error, |error| error.get_message() == Some("has already been taken"));
}

#[test]
fn asserting_on_errors() {
    let changeset = Changeset::for_create(User, "register", map! { email: "x" }, ());
    let is_about_the_email = |error: &AshError| error.get_field() == Some(atom!("email"));
    let error = assert_has_error(&changeset, is_about_the_email);
    assert_eq!(error.kind(), ErrorKind::InvalidAttribute);
    assert_has_error_of(&changeset, Some(ErrorClass::Invalid), is_about_the_email);
    refute_has_error(&changeset, |error| error.get_field() == Some(atom!("username")));

    let result = ash::create(changeset, ());
    assert_has_error(&result, is_about_the_email);
    let query = Query::new(User).filter_input(map! { password: "x" });
    assert_has_error(&query, |error| error.kind() == ErrorKind::NoSuchField);
    let created = generate(registered(map! {}));
    refute_has_error(&created, |_| true);
}

#[test]
fn comparing_without_metadata() {
    let created = generate(registered(map! {})).unwrap();
    let other = generate(registered(map! {})).unwrap();
    let read = ash::get(User, created["id"].clone(), ()).unwrap();
    assert_stripped_eq!(created, read);
    assert_stripped_ne!(created, other);
    let all = ash::read(User, ()).unwrap().into_records();
    assert_stripped_in!(created, all);
    assert_stripped_not_in!(created, vec![other]);
}
