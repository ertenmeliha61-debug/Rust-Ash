//! `documentation/topics/security/actors-and-authorization.md`

use super::*;
use crate::support::{see, seen};
use ash::resource::BulkStrategy;

/// The same resource, in domains that authorize in different ways.
macro_rules! domains {
    ($($module:ident { $($authorization:tt)* })*) => {$(
        mod $module {
            use super::*;

            domain! {
                pub Blog;
                authorization { $($authorization)* }
                resources {
                    resource Post { define :create_post, action: :create }
                    resource Open
                }
            }
            resource! {
                pub Post, domain: Blog, data_layer: Ets, authorizers: [PolicyAuthorizer];
                ets { private? true }
                attributes {
                    uuid_primary_key :id
                    attribute :title, :string, public?: true
                }
                relationships { belongs_to :original, Post { public? true } }
                actions {
                    default_accept :*
                    defaults [:read, :destroy, create: :*, update: :*]
                    action :ping, :string { run |_, _| Ok("pong") }
                }
                // Hooks see the actor that a subject was built with.
                changes {
                    change |changeset, context| {
                        see(format!("change by {:?}", context.actor));
                        changeset
                    }
                }
                preparations {
                    prepare |query, context| {
                        see(format!("read by {:?}", context.actor));
                        query
                    }
                }
                policies { policy always() { authorize_if actor_attribute_equals(:admin, true) } }
            }
            // Has no authorizers
            resource! {
                pub Open, domain: Blog, data_layer: Ets;
                ets { private? true }
                attributes { uuid_primary_key :id }
                actions { defaults [:read, :create] }
            }
        }
    )*};
}
domains! {
    by_default {}
    always { authorize :always }
    when_requested { authorize :when_requested }
    with_actor { require_actor? true }
}

fn admin() -> Value {
    map! { admin: true }.into()
}
fn guest() -> Value {
    map! { admin: false }.into()
}
#[track_caller]
fn assert_forbidden<T: std::fmt::Debug>(result: Result<T>) {
    assert_eq!(result.unwrap_err().class(), ErrorClass::Forbidden);
}

#[test]
fn options_are_given_when_building() {
    use by_default::*;
    let create = |opts: Opts| {
        ash::create(Changeset::for_create(Post, "create", map! { title: "Post Title" }, opts), ())
    };
    create(opts! { actor: admin(), authorize: true }).unwrap();
    assert_forbidden(create(opts! { actor: guest(), authorize: true }));
    // Without a changeset, query or input, they are given to the function.
    assert_eq!(ash::count(Post, opts! { actor: admin(), authorize: true }).unwrap(), 1);
    assert_forbidden(ash::count(Post, opts! { actor: guest(), authorize: true }));
    // Code interfaces accept them, too.
    Blog::create_post(map! { title: "x" }, opts! { actor: admin() }).unwrap();
    assert_forbidden(Blog::create_post(map! { title: "x" }, opts! { authorize: true }));
}

#[test]
fn hooks_see_the_actor_of_the_subject() {
    use by_default::*;
    seen();
    let query = Query::new(Post::resource()).for_read("read", map! {}, opts! { actor: admin() });
    ash::read(query, ()).unwrap();
    assert_eq!(seen(), ["read by Some(%{admin: true})"]);
    // Too late for the preparation
    let query = Query::new(Post::resource()).for_read("read", map! {}, ());
    ash::read(query, opts! { actor: admin() }).unwrap();
    assert_eq!(seen(), ["read by None"]);
}

#[test]
fn authorize_when_requested_is_decided_when_building() {
    use when_requested::*;
    let post = Blog::create_post(map! { title: "x" }, ()).unwrap();
    let late = || opts! { actor: guest() };
    // Built without an actor: these are not authorized.
    let query = || Query::new(Post::resource()).for_read("read", map! {}, ());
    let input = || ActionInput::for_action(Post, "ping", map! {}, ());
    let change = |action| Changeset::for_action(&post, action, map! {}, ());
    ash::read(query(), late()).unwrap();
    ash::create(Changeset::for_create(Post, "create", map! {}, ()), late()).unwrap();
    ash::update(change("update"), late()).unwrap();
    ash::run_action(input(), late()).unwrap();
    ash::destroy(change("destroy"), late()).unwrap();
    // But they are when it is asked for.
    let asked = || late().authorize(true);
    assert_forbidden(ash::read(query(), asked()));
    // What is not built yet is authorized as soon as there is an actor.
    assert_forbidden(ash::read(Post, late()));
    assert_forbidden(ash::create_input(Post, map! {}, late()));
    assert_forbidden(ash::count(Post, late()));
}

#[test]
fn bulk_actions_and_loads_use_the_actor_of_the_query() {
    use by_default::*;
    Blog::create_post(map! { title: "x" }, opts! { actor: admin() }).unwrap();
    let query = |actor: Value| {
        Query::new(Post::resource()).for_read("read", map! {}, opts! { actor: actor })
    };
    let update = |query: Query, opts: Opts| {
        ash::bulk_update(
            query,
            "update",
            map! { title: "y" },
            opts.strategy(&[BulkStrategy::Stream]),
        )
    };
    assert!(update(query(admin()), Opts::new()).is_success());
    assert!(!update(query(guest()), Opts::new()).is_success());
    assert!(!update(query(admin()), opts! { actor: guest() }).is_success());

    let load = |actor: Value, opts: Opts| {
        let post = ash::read_one(Post, opts! { actor: admin() }).unwrap().unwrap();
        ash::load_query(post, query(actor).load("original"), opts)
    };
    assert!(load(admin(), Opts::new()).unwrap()["original"].is_nil());
    assert_forbidden(load(guest(), Opts::new()));
    assert_forbidden(load(admin(), opts! { actor: guest() }));
}

#[test]
fn default_of_authorize() {
    // `true`, so it can be omitted.
    assert_forbidden(ash::read(by_default::Post, ()));
    assert_forbidden(ash::read(by_default::Post, opts! { actor: guest() }));
    ash::read(by_default::Post, opts! { authorize: false }).unwrap();
    // Everything is allowed without authorizers.
    ash::read(by_default::Open, opts! { authorize: true }).unwrap();
    ash::create_input(by_default::Open, map! {}, ()).unwrap();
}

#[test]
fn authorization_of_a_domain() {
    ash::read(always::Post, opts! { actor: admin() }).unwrap();
    assert_forbidden(ash::read(always::Post, ()));
    // Turning it off is an error, whoever asks.
    let error = ash::read(always::Post, opts! { actor: admin(), authorize: false }).unwrap_err();
    assert!(error.has_kind(ErrorKind::DomainRequiresAuthorization), "{error}");

    ash::read(when_requested::Post, ()).unwrap();
    assert_forbidden(ash::read(when_requested::Post, opts! { authorize: true }));
    // `nil` is an actor.
    assert_forbidden(ash::read(when_requested::Post, opts! { actor: Value::Nil }));
    ash::read(when_requested::Post, opts! { actor: guest(), authorize: false }).unwrap();
}

#[test]
fn requiring_an_actor() {
    use with_actor::*;
    let error = ash::read(Open, ()).unwrap_err();
    assert!(error.has_kind(ErrorKind::DomainRequiresActor), "{error}");
    let error = ash::create_input(Open, map! {}, ()).unwrap_err();
    assert!(error.has_kind(ErrorKind::DomainRequiresActor), "{error}");
    // Only the option is required.
    ash::read(Open, opts! { actor: Value::Nil }).unwrap();
    ash::create_input(Open, map! {}, opts! { actor: Value::Nil }).unwrap();
}
