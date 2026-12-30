//! Tests of the reactor steps for actions.

use ash::data_layer::mnesia::Mnesia;
use ash::notifier::{Notification, Notifier};
use ash::prelude::*;
use ash::reactor::{
    self, ActionStep, BuilderExt, Completion, ContextExt, ForEach, MermaidOptions, Options,
    Reactor, SuccessState, TemplateExt, Undo, action, ash_step, bulk_create, bulk_destroy,
    bulk_update, change, create, destroy, element, get, input, load, read, read_one, result,
    transaction, update, value,
};
use ash::resource::validation::Validation;
use ash::tracer::TracerRef;
use ash::tracer::simple::{Simple, gather_spans};
use ash::value::RecordState;
use ash::{BulkResult, BulkStatus};
use parking_lot::Mutex;
use std::cell::RefCell;
use std::sync::LazyLock;

struct Recorder;
thread_local! {
    static RECEIVED: RefCell<Vec<Notification>> = const { RefCell::new(vec![]) };
}
impl Notifier for Recorder {
    fn notify(&self, notification: &Notification) {
        RECEIVED.with_borrow_mut(|all| all.push(notification.clone()));
    }
}
fn received() -> Vec<Notification> {
    RECEIVED.take()
}

domain! {
    ReactorDomain;
    resources { allow_unregistered? true }
}
resource! {
    Author, domain: ReactorDomain, data_layer: Ets;
    ets { private? true }
    multitenancy { strategy :attribute  attribute :organisation  global? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, allow_nil?: false, public?: true
        attribute :organisation, :string, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        destroy :undo_create {
            argument :changeset, :struct, constraints: [instance_of: "Ash.Changeset"]
        }
    }
    relationships { has_many :posts, Post, public?: true }
}
resource! {
    Post, domain: ReactorDomain, data_layer: Ets, notifiers: [Recorder],
        authorizers: [PolicyAuthorizer];
    ets { private? true }
    policies {
        policy action(:forbidden_update) { forbid_if always() }
        policy always() { authorize_if always() }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
        attribute :sub_title, :string, public?: true
        attribute :number, :integer, public?: true
        attribute :metadata, :map, public?: true
        attribute :private_title, :string
        attribute :deleted, :boolean, default: false, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        create :with_actor_as_author { change relate_actor(:author) }
        create :undo_destroy {
            accept []
            argument :record, :struct, allow_nil?: false, constraints: [instance_of: Post]
            change |changeset, _context| {
                let record = changeset.get_argument("record");
                ["id", "title", "sub_title"].iter().fold(changeset, |changeset, name| {
                    changeset.force_change_attribute(*name, record.field(*name))
                })
            }
        }
        read :with_title {
            argument :title, :string, allow_nil?: false
            filter expr(title == ^arg(:title))
        }
        update :forbidden_update { accept [:title] }
        update :undo_update {
            require_atomic? false
            argument :changeset, :struct, constraints: [instance_of: "Ash.Changeset"]
            change |changeset, _context| {
                let original = changeset.get_argument("changeset");
                let ash::Value::Opaque(original) = &original else { return changeset };
                let title = original.downcast_ref::<Changeset>().unwrap().get_data("title");
                changeset.force_change_attribute("title", title)
            }
        }
        update :soft_delete {
            accept []
            argument :changeset, :struct, constraints: [instance_of: "Ash.Changeset"]
            change set_attribute(:deleted, true)
        }
        action :destroy_all {
            argument :bulk_result, :struct, constraints: [instance_of: "Ash.BulkResult"]
            run |input, _context| {
                let ash::Value::Opaque(result) = input.get_argument("bulk_result") else {
                    return Err("there is no result".into());
                };
                let records = result.downcast_ref::<BulkResult>().unwrap().records.clone();
                ash::bulk_destroy(records.unwrap(), "destroy", (), ());
                Ok(())
            }
        }
        action :celebrate, :string {
            argument :excitement, :integer, default: 3, allow_nil?: false
            run |input, _context| {
                let suffix = input.context.get_atom("suffix").map(|suffix| suffix.to_string());
                let suffix = suffix.unwrap_or_default();
                let excitement = input.get_argument("excitement").as_int().unwrap() as usize;
                Ok(format!("W{}t{suffix}", "o".repeat(excitement)))
            }
        }
        action :undo_celebrate {
            argument :result_to_undo, :string
            run |input, _context| {
                create_post(&format!("undone {}", input.get_argument("result_to_undo")));
                Ok(())
            }
        }
    }
    relationships { belongs_to :author, Author, public?: true }
}
resource! {
    TransactionalPost, domain: ReactorDomain, data_layer: Mnesia, notifiers: [Recorder];
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*]
    }
}
fn start_mnesia() -> impl Sized {
    static TEST: Mutex<()> = Mutex::new(());
    let guard = TEST.lock();
    let store = crate::support::start_mnesia(&[TransactionalPost::resource()]);
    let opts = opts! { strategy: &[ash::resource::BulkStrategy::Stream], return_errors: true };
    let result = ash::bulk_destroy(TransactionalPost::resource(), "destroy", (), opts);
    assert!(result.is_success(), "{result:?}");
    received();
    (store, guard)
}

fn create_post(title: &str) -> Record {
    ash::create(Changeset::for_create(Post, "create", map! { title: title }, ()), ()).unwrap()
}
fn titles() -> Vec<String> {
    let mut titles: Vec<String> =
        ash::read(Post, ()).unwrap().iter().map(|post| post["title"].to_string()).collect();
    titles.sort();
    titles
}
fn run(reactor: &Reactor, inputs: Map) -> Result<Value> {
    reactor::run_with(reactor, inputs, (), &Options::sync())
}
fn fail(after: &str) -> ash::reactor::Flunk {
    reactor::flunk("fail", "oh no").wait_for(after)
}
fn build(builder: ash::reactor::Builder) -> Reactor {
    builder.build().unwrap_or_else(|error| panic!("{error}"))
}

// ---------------------------------------------------------------------------------- Creating

#[test]
fn create_steps_create_records() {
    let reactor = build(
        reactor::builder("create").input("title").input("sub_title").step(
            create("post", Post)
                .action("create")
                .input("title", input("title"))
                .input("sub_title", input("sub_title")),
        ),
    );
    let post = run(&reactor, map! { title: "Title", sub_title: "Sub-title" }).unwrap();
    assert_eq!(post.field("title"), "Title".into());
    assert_eq!(post.field("sub_title"), "Sub-title".into());
    assert_eq!(post.as_record().unwrap().state, RecordState::Loaded);
    assert_eq!(received().len(), 1);
}

#[test]
fn inputs_can_be_transformed_together() {
    let reactor = build(
        reactor::builder("transform").input("title").step(
            create("post", Post)
                .inputs_with([("title", input("title"))], |input: Map| {
                    let title = input.get_atom("title").unwrap().to_string();
                    Ok::<_, AshError>(map! { title: title.to_uppercase() })
                })
                .inputs_with([("whatever", input("title"))], |input: Map| {
                    let title = input.get_atom("whatever").unwrap().to_string();
                    Ok::<_, AshError>(map! { sub_title: title.to_lowercase() })
                })
                .input("number", value(5)),
        ),
    );
    let post = run(&reactor, map! { title: "Title" }).unwrap();
    assert_eq!(post.field("title"), "TITLE".into());
    assert_eq!(post.field("sub_title"), "title".into());
    assert_eq!(post.field("number"), 5.into());
}

#[test]
fn steps_have_an_actor_and_a_tenant() {
    let reactor = build(
        reactor::builder("actor")
            .input("name")
            .input("organisation")
            .step(
                create("author", Author).input("name", input("name")).tenant(input("organisation")),
            )
            .step(
                create("post", Post)
                    .action("with_actor_as_author")
                    .input("title", value("Title"))
                    .actor(result("author"))
                    .load(LoadStatement::from("author")),
            ),
    );
    let post = run(&reactor, map! { name: "Marty", organisation: "Hill Valley" }).unwrap();
    let author = post.field("author");
    assert_eq!(author.field("name"), "Marty".into());
    assert_eq!(author.field("organisation"), "Hill Valley".into());
}

#[test]
fn the_actor_of_the_reactor_is_used_by_default() {
    let reactor = build(
        reactor::builder("actor").step(
            create("post", Post)
                .action("with_actor_as_author")
                .input("title", value("Title"))
                .load(LoadStatement::from("author")),
        ),
    );
    let author = Changeset::for_create(Author, "create", map! { name: "Doc" }, ());
    let author = ash::create(author, ()).unwrap();
    let post = reactor::run(&reactor, map! {}, opts! { actor: &author }).unwrap();
    assert_eq!(post.field("author").field("name"), "Doc".into());
}

#[test]
fn creates_are_undone() {
    let undone = |undo_action: &str| {
        let post = create("post", Post)
            .input("title", value("Title"))
            .undo(Undo::Always, undo_action.to_string());
        run(&build(reactor::builder("undo").step(post).step(fail("post"))), map! {}).unwrap_err()
    };
    let error = undone("soft_delete");
    assert!(error.to_string().contains("oh no"), "{error}");
    let posts = ash::read(Post, ()).unwrap();
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0]["deleted"], true.into());
    // Nobody hears of changes that were undone.
    assert!(received().is_empty());

    let author =
        create("author", Author).input("name", value("Marty")).undo(Undo::Always, "undo_create");
    let reactor = build(reactor::builder("undo").step(author).step(fail("author")));
    run(&reactor, map! {}).unwrap_err();
    assert!(ash::read(Author, ()).unwrap().is_empty());
}

#[test]
fn a_changeset_can_be_the_start() {
    let reactor = build(
        reactor::builder("changeset")
            .step(ash_step("changeset", |_, _| {
                let input = map! { title: "Foo", sub_title: "Bar" };
                Ok::<_, AshError>(Changeset::for_create(Post, "create", input, ()))
            }))
            .step(create("post", Post).initial(result("changeset"))),
    );
    let post = run(&reactor, map! {}).unwrap();
    assert_eq!(post.field("title"), "Foo".into());
    assert_eq!(post.field("sub_title"), "Bar".into());
}

#[test]
fn definitions_are_checked() {
    let message = |step: ActionStep<reactor::Create>| {
        let builder = reactor::builder("invalid").input("x").step(step);
        builder.build().unwrap_err().to_string()
    };
    let unknown = message(create("post", Post).input("subtitle", input("x")));
    assert!(unknown.contains("refers to an input named `subtitle` which doesn't exist"));
    let twice = message(
        create("post", Post)
            .inputs_with([("title", input("x"))], Ok::<Map, AshError>)
            .input("title", input("x")),
    );
    assert!(twice.contains("defines multiple inputs for `title`"), "{twice}");
    let action = message(create("post", Post).action("nope"));
    assert!(action.contains("refers to an action named `nope` which doesn't exist"), "{action}");
    let undo = |action: &'static str| message(create("post", Post).undo(Undo::Always, action));
    assert!(undo("nope").contains("No action found matching the name `nope`"));
    assert!(undo("read").contains("should be either a destroy or an update action"));
    let identity = message(create("post", Post).upsert(true).upsert_identity("nope"));
    assert!(identity.contains("refers to an identity named `nope`"), "{identity}");
    let get = reactor::builder("invalid").step(get("post", Post)).build().unwrap_err();
    assert!(get.to_string().contains("At least one lookup field"), "{get}");
}

// ----------------------------------------------------------------------- Updating, destroying

#[test]
fn update_steps_update_and_are_undone() {
    let post = create_post("Old");
    let update_post = || {
        update("post", Post, input("post"))
            .input("title", value("New"))
            .input("sub_title", value("Sub"))
            .undo(Undo::Always, "undo_update")
    };
    let failing =
        build(reactor::builder("update").input("post").step(update_post()).step(fail("post")));
    run(&failing, map! { post: &post }).unwrap_err();
    assert_eq!(titles(), ["Old"]);

    let reactor = build(reactor::builder("update").input("post").step(update_post()));
    let updated = run(&reactor, map! { post: &post }).unwrap();
    assert_eq!(updated.field("id"), post["id"]);
    assert_eq!(updated.field("sub_title"), "Sub".into());
    assert_eq!(titles(), ["New"]);
}

#[test]
fn destroy_steps_destroy_and_are_undone() {
    let post = create_post("Title");
    let inputs = || map! { post: &post };
    let destroy_post = || destroy("post", Post, input("post"));
    let undone = destroy_post().undo(Undo::Always, "undo_destroy");
    let failing = build(reactor::builder("destroy").input("post").step(undone).step(fail("post")));
    run(&failing, inputs()).unwrap_err();
    assert_eq!(titles(), ["Title"]);

    let returning = destroy_post().return_destroyed(true);
    let reactor = build(reactor::builder("destroy").input("post").step(returning));
    let destroyed = run(&reactor, inputs()).unwrap();
    assert_eq!(destroyed.field("id"), post["id"]);
    assert_eq!(destroyed.as_record().unwrap().state, RecordState::Deleted);
    assert!(titles().is_empty());

    let post = create_post("Title");
    let reactor = build(reactor::builder("destroy").input("post").step(destroy_post()));
    assert_eq!(run(&reactor, map! { post: &post }).unwrap(), Value::atom("ok"));
}

// ------------------------------------------------------------------------------- Reading

#[test]
fn read_steps() {
    create_post("Marty");
    let doc = create_post("Doc");
    let all = build(reactor::builder("read").step(read("posts", Post)));
    assert_eq!(run(&all, map! {}).unwrap().as_list().unwrap().len(), 2);

    let one = |fail: bool| {
        let step = read_one("post", Post)
            .action("with_title")
            .input("title", input("title"))
            .fail_on_not_found(fail);
        build(reactor::builder("read_one").input("title").step(step))
    };
    assert_eq!(run(&one(false), map! { title: "Doc" }).unwrap().field("id"), doc["id"]);
    assert_eq!(run(&one(false), map! { title: "Biff" }).unwrap(), Value::Nil);
    let error = run(&one(true), map! { title: "Biff" }).unwrap_err();
    assert!(error.has_kind(ErrorKind::NotFound), "{error}");
    create_post("Doc");
    let error = run(&one(false), map! { title: "Doc" }).unwrap_err();
    assert!(error.has_kind(ErrorKind::MultipleResults), "{error}");
}

#[test]
fn get_steps() {
    let input_map = map! {
        title: "Marty", number: 42, metadata: map! { ("eq"): "Marty" }
    };
    let post = ash::create(Changeset::for_create(Post, "create", input_map, ()), ()).unwrap();
    create_post("Doc");
    let by = |field: &'static str, wanted: Value| {
        let step = get("post", Post).by(field, input("value"));
        let reactor = build(reactor::builder("get").input("value").step(step));
        run(&reactor, map! { value: wanted })
    };
    assert_eq!(by("id", post["id"].clone()).unwrap().field("id"), post["id"]);
    assert_eq!(by("title", "Biff".into()).unwrap(), Value::Nil);
    assert_eq!(by("number", "42".into()).unwrap().field("id"), post["id"]);
    assert!(by("number", "invalid".into()).is_err());
    assert!(by("number", Value::Nil).is_err());
    let metadata = map! { ("eq"): "Marty" }.into();
    assert_eq!(by("metadata", metadata).unwrap().field("id"), post["id"]);

    // The fields and the input of the action are independent.
    let step = get("post", Post)
        .action("with_title")
        .by("title", input("lookup"))
        .input("title", input("action"));
    let both = build(reactor::builder("get").input("lookup").input("action").step(step));
    let found = |lookup: &str, action: &str| {
        !run(&both, map! { lookup: lookup, action: action }).unwrap().is_nil()
    };
    assert!(found("Marty", "Marty") && !found("Marty", "Doc") && !found("Doc", "Marty"));
}

#[test]
fn load_steps() {
    let reactor = build(
        reactor::builder("load")
            .step(create("author", Author).input("name", value("Marty")))
            .step(
                create("post", Post)
                    .input("title", value("Title"))
                    .input("author_id", result("author").at("id")),
            )
            .step(load("loaded", result("author"), value(list!["posts"])).wait_for("post"))
            .step(
                load("many", input("authors"), LoadStatement::from("posts"))
                    .wait_for("post")
                    .strict(true),
            )
            .input("authors")
            .returns("loaded"),
    );
    let author = run(&reactor, map! { authors: list![] }).unwrap();
    assert_eq!(author.as_record().unwrap().related_list("posts").len(), 1);
}

// --------------------------------------------------------------------------- Generic actions

#[test]
fn action_steps_run_generic_actions() {
    let celebrate = || {
        action("celebrate", Post, "celebrate")
            .input("excitement", input("excitement"))
            .context(value(map! { suffix: "!" }))
    };
    let run_step = |step, excitement: i64| {
        let builder = reactor::builder("action").input("excitement").step(step);
        run(&build(builder), map! { excitement: excitement }).unwrap()
    };
    assert_eq!(run_step(celebrate(), 7), "Wooooooot!".into());
    let guarded = || celebrate().when(|input, _| input.get_atom("excitement") > Some(&3.into()));
    assert_eq!(run_step(guarded(), 7), "Wooooooot!".into());
    assert_eq!(run_step(guarded(), 2), Value::Nil);

    let undone = celebrate().undo(Undo::Always, "undo_celebrate");
    let builder = reactor::builder("action").input("excitement").step(undone);
    run(&build(builder.step(fail("celebrate"))), map! { excitement: 1 }).unwrap_err();
    assert_eq!(titles(), ["undone Wot!"]);
}

// ------------------------------------------------------------------------------------- Bulk

fn posts(count: usize) -> Value {
    (0..count).map(|n| Value::from(map! { title: format!("Post {n}") })).collect::<Vec<_>>().into()
}
#[test]
fn bulk_steps() {
    let reactor = build(
        reactor::builder("bulk")
            .input("posts")
            .step(
                bulk_create("created", Post, input("posts"))
                    .options(|opts| opts.return_records(true).notify(true))
                    .notification_metadata(value(map! { source: "reactor" })),
            )
            .step(
                ash_step("records", |arguments, _| {
                    let ash::Value::Opaque(result) = arguments.value("result") else {
                        return Err("there is no result".to_string());
                    };
                    let result = result.downcast_ref::<BulkResult>().unwrap();
                    assert!(result.errors.is_none() && result.notifications.is_none());
                    assert!(received().is_empty());
                    Ok(result.records.clone())
                })
                .argument("result", result("created")),
            )
            .step(
                bulk_update("updated", Post, result("records"))
                    .input("title", value("Updated"))
                    .options(|opts| opts.strategy(&[ash::resource::BulkStrategy::Stream])),
            )
            .step(
                bulk_destroy("destroyed", Post, value(Query::new(Post).filter(expr!(number == 1))))
                    .wait_for("updated"),
            ),
    );
    let Value::Opaque(last) = run(&reactor, map! { posts: posts(3) }).unwrap() else {
        panic!("a bulk result is opaque")
    };
    assert_eq!(last.downcast_ref::<BulkResult>().unwrap().status, BulkStatus::Success);
    assert_eq!(titles(), ["Updated", "Updated", "Updated"]);
    let received = received();
    assert_eq!(received.len(), 3);
    assert!(received.iter().all(|n| n.metadata == map! { source: "reactor" }));
}

#[test]
fn bulk_steps_can_fail_and_be_undone() {
    let input_with_error = list![map! { title: "Good" }, map! { title: Value::Nil }];
    let step = |state| {
        let step = bulk_create("posts", Post, input("posts")).success_state(state);
        build(reactor::builder("bulk").input("posts").step(step))
    };
    let error = run(&step(SuccessState::Success), map! { posts: &input_with_error }).unwrap_err();
    assert!(error.has_kind(ErrorKind::Required), "{error}");
    run(&step(SuccessState::PartialSuccess), map! { posts: input_with_error }).unwrap();

    let forbidden = bulk_update("posts", Post, value(Query::new(Post)))
        .action("forbidden_update")
        .input("title", value("x"))
        .authorize(true)
        .options(|opts| opts.strategy(&[ash::resource::BulkStrategy::Stream]));
    let error = run(&build(reactor::builder("bulk").step(forbidden)), map! {}).unwrap_err();
    assert!(error.has_kind(ErrorKind::Policy), "{error}");

    let before = titles();
    let undone = bulk_create("posts", Post, input("posts"))
        .options(|opts| opts.return_records(true))
        .undo(Undo::Always, "destroy_all");
    let reactor = build(reactor::builder("bulk").input("posts").step(undone).step(fail("posts")));
    run(&reactor, map! { posts: posts(3) }).unwrap_err();
    assert_eq!(titles(), before);

    let message = |step: ActionStep<reactor::BulkCreate>| {
        reactor::builder("bulk").step(step).build().unwrap_err().to_string()
    };
    let new = || bulk_create("posts", Post, value(list![]));
    assert!(message(new().options(|opts| opts.sorted(true))).contains("`sorted?` has no effect"));
    assert!(message(new().options(|opts| opts.select(&["id"]))).contains("`select` has no effect"));
    let transaction = message(new().options(|opts| {
        opts.rollback_on_error(true).transaction(ash::opts::BulkTransaction::None)
    }));
    assert!(transaction.contains("`rollback_on_error?` has no effect"), "{transaction}");
    let undo = message(new().undo(Undo::Always, "celebrate"));
    assert!(undo.contains("should take a single `bulk_result` argument"), "{undo}");
}

// --------------------------------------------------------------------------------- Changes

fn changeset_of(value: Value) -> Changeset {
    let Value::Opaque(changeset) = value else { panic!("expected a changeset, got {value:?}") };
    changeset.downcast_ref::<Changeset>().unwrap().clone()
}
struct FailingValidation;
impl Validation for FailingValidation {
    fn validate(&self, _: SubjectRef<'_>, _: &Context) -> Result<()> {
        Err("never".into())
    }
}
#[test]
fn change_steps_change_changesets() {
    use ash::resource::change::builtins::set_attribute;
    use ash::resource::validation::builtins::absent;
    let set_title = || {
        change("changeset", input("initial"), set_attribute("title", expr!(^arg(:title)), kw! {}))
            .argument("title", input("title"))
    };
    let run_step = |step: reactor::ChangeStep, initial: Value| {
        let builder = reactor::builder("change").input("initial").input("title").step(step);
        run(&build(builder), map! { initial: initial, title: "Title" })
    };
    let changeset = changeset_of(run_step(set_title(), Post::resource().into()).unwrap());
    assert_eq!(changeset.get_attribute("title"), "Title".into());
    // The arguments of the step are gone.
    assert_eq!(changeset.fetch_argument("title"), None);
    let changeset = Changeset::for_create(changeset, "create", (), ());
    assert!(changeset.valid, "{:?}", changeset.errors);

    let mut invalid = Changeset::new(Post::resource());
    invalid.valid = false;
    let unchanged = run_step(set_title().only_when_valid(true), invalid.clone().into()).unwrap();
    assert!(!changeset_of(unchanged).changing_attribute("title"));
    assert!(run_step(set_title().fail_if_invalid(true), invalid.into()).is_err());

    let with_title = Changeset::for_create(Post, "create", map! { title: "Explicit" }, ());
    let unchanged =
        run_step(set_title().where_(absent(vec![atom!("title")], kw! {})), with_title.into());
    assert_eq!(changeset_of(unchanged.unwrap()).get_attribute("title"), "Explicit".into());
    let skipped = run_step(set_title().where_(FailingValidation), Post::resource().into());
    assert!(!changeset_of(skipped.unwrap()).changing_attribute("title"));
}

// ----------------------------------------------------------------------------- Transactions

#[test]
fn transactions_roll_back() {
    let _guard = start_mnesia();
    let resource = TransactionalPost::resource();
    let new = |name: &'static str, title: &str| {
        create(name, TransactionalPost).input("title", value(title))
    };
    let posts = || -> Vec<Value> {
        ash::read(resource, ()).unwrap().iter().map(|post| post["title"].clone()).collect()
    };
    let failing =
        transaction("posts", [resource]).step(new("one", "One").undo(Undo::Never, "")).step(
            ash_step("check", |_, _| {
                assert!(ash::data_layer::in_transaction(TransactionalPost::resource()));
                Err::<Value, _>("oh no")
            })
            .wait_for("one"),
        );
    let error = run(&build(reactor::builder("transaction").step(failing)), map! {}).unwrap_err();
    assert!(error.to_string().contains("oh no"), "{error}");
    assert!(posts().is_empty());
    assert!(received().is_empty());

    // Steps in the transaction can use everything from the outside.
    let outer = transaction("posts", [resource])
        .step(create("one", TransactionalPost).input("title", input("title")))
        .step(create("two", TransactionalPost).input("title", result("title").at("text")))
        .returns("one");
    let reactor = build(
        reactor::builder("transaction")
            .input("title")
            .step(ash_step("title", |_, _| Ok::<_, AshError>(map! { text: "Two" })))
            .step(outer),
    );
    // Asynchronous steps around a transaction do not change that it runs in a single thread.
    let one = reactor::run(&reactor, map! { title: "One" }, ()).unwrap();
    assert_eq!(one.field("title"), "One".into());
    assert_eq!(posts().len(), 2);
    assert_eq!(received().len(), 2);
}

#[test]
fn transactions_need_a_data_layer_with_transactions() {
    let step = transaction("posts", [Post]).step(read("read", Post));
    let error = reactor::builder("transaction").step(step).build().unwrap_err().to_string();
    assert!(error.contains("does not support transactions"), "{error}");
}

// --------------------------------------------------------------------- Notifications, tracing

#[test]
fn notifications_are_sent_when_the_reactor_is_complete() {
    let nothing_sent = |name: &'static str| {
        ash_step(name, |_, _| {
            assert!(received().is_empty());
            Ok::<_, AshError>(())
        })
    };
    let returning = ash_step("post", |_, context| {
        let opts = context.to_opts().return_notifications(true);
        let changeset = Changeset::for_create(Post, "create", map! { title: "Title" }, ());
        ash::create_returning_notifications(changeset, opts)
    });
    let inner = build(
        reactor::builder("inner").step(returning).step(nothing_sent("check").wait_for("post")),
    );
    let outer = build(
        reactor::builder("outer")
            .step(reactor::Compose::new("inner", inner))
            .step(nothing_sent("check").wait_for("inner")),
    );
    run(&outer, map! {}).unwrap();
    assert_eq!(received().len(), 1);
}

#[test]
fn notifications_survive_halting() {
    let halting = build(
        reactor::builder("halting")
            .step(create("post", Post).input("title", value("Title")))
            .step(
                ash_step("halt", |_, _| Ok::<_, AshError>(reactor::Outcome::halt(true)))
                    .wait_for("post"),
            )
            .step(ash_step("last", |_, _| Ok::<_, AshError>(1)).wait_for("halt")),
    );
    let mut execution = halting.start((), reactor::context_from(())).unwrap();
    assert!(matches!(execution.run(&Options::sync()).unwrap(), Completion::Halted));
    assert!(received().is_empty());
    let completion = execution.run(&Options::sync()).unwrap();
    assert!(matches!(completion, Completion::Complete(Value::Int(1))));
    assert_eq!(received().len(), 1);
}

#[test]
fn steps_in_other_threads_are_traced() {
    let reactor = build(
        reactor::builder("trace")
            .step(create("created", Post).input("title", value("One")))
            .step(
                read_one("reloaded", Post)
                    .action("with_title")
                    .input("title", result("created").at("title")),
            )
            .step(update("updated", Post, result("reloaded")).input("title", value("Two")))
            .step(create("other", Post).input("title", value("Other")))
            .step(destroy("destroyed", Post, result("updated"))),
    );
    for options in [Options::sync(), Options::new().max_concurrency(4)] {
        let opts = opts! { tracer: TracerRef::new(Simple) };
        reactor::run_with(&reactor, map! {}, opts, &options).unwrap();
        let names: Vec<String> = gather_spans().into_iter().map(|span| span.name).collect();
        let position = |name: &str| {
            names.iter().position(|n| n == name).unwrap_or_else(|| panic!("{name}: {names:?}"))
        };
        let created = position("reactor_domain:post.create");
        let read = position("reactor_domain:post.with_title");
        let updated = position("reactor_domain:post.update");
        let destroyed = position("reactor_domain:post.destroy");
        assert!(created < read && read < updated && updated < destroyed, "{names:?}");
        assert!(position("changeset:post:create") <= created);
    }
}

// -------------------------------------------------------------------------------- Everything

static GREET: LazyLock<Reactor> = LazyLock::new(|| {
    let actor = ash_step("actor", |_, context| Ok::<_, AshError>(context.ash().actor()));
    let text = reactor::template("text", "{greeting} {whom}, from {actor}")
        .argument("greeting", input("greeting"))
        .argument("whom", input("whom"))
        .argument("actor", result("actor"));
    let greeting = reactor::Input::new("greeting").default("Hi");
    build(reactor::builder("greet").input("whom").input(greeting).step(actor).step(text))
});
resource! {
    Greeter, domain: ReactorDomain;
    actions {
        action :greet, :string {
            argument :whom, :string
            run (reactor::run_reactor(&GREET))
        }
        action :greet_directly, :string {
            argument :whom, :string
            run (&*GREET)
        }
        action :incomplete, :string { run (&*GREET) }
    }
}

#[test]
fn actions_can_be_implemented_by_reactors() {
    for action in ["greet", "greet_directly"] {
        let opts = opts! { actor: "Doc" };
        let input = ActionInput::for_action(Greeter, action, map! { whom: "Marty" }, opts);
        assert_eq!(ash::run_action(input, ()).unwrap(), "Hi Marty, from Doc".into());
    }
    let error = Greeter::resource().verify().unwrap_err().to_string();
    assert!(error.contains("arguments for all the Reactor's inputs.  Missing `:whom`"), "{error}");
}

#[test]
fn reactors_inside_of_a_transaction_are_part_of_it() {
    let _guard = start_mnesia();
    let resource = TransactionalPost::resource();
    let posts = ["one", "two"].map(|name| {
        ash_step(name, move |_, context| {
            assert!(ash::data_layer::in_transaction(TransactionalPost::resource()));
            let opts = context.to_opts().return_notifications(true);
            let input = map! { title: name };
            let changeset = Changeset::for_create(TransactionalPost, "create", input, ());
            ash::create_returning_notifications(changeset, opts)
        })
    });
    let reactor = build(reactor::builder("transaction").step(posts.to_vec()));
    let failed: Result<Value> = ash::transact(&[resource], || {
        reactor::run(&reactor, map! {}, ())?;
        Err("changed my mind".into())
    });
    failed.unwrap_err();
    assert!(ash::read(resource, ()).unwrap().is_empty());
    assert!(received().is_empty());

    ash::transact(&[resource], || {
        reactor::run(&reactor, map! {}, ())?;
        assert!(received().is_empty());
        Ok(())
    })
    .unwrap();
    assert_eq!(received().len(), 2);
}

#[test]
fn steps_combine_with_the_ones_of_the_engine() {
    let reactor = build(
        reactor::builder("everything")
            .default_domain(ReactorDomain::domain())
            .input("titles")
            .step(
                ForEach::new("posts", input("titles"))
                    .step(create("post", Post).input("title", element("posts")))
                    .step(
                        ash_step("id", |arguments, _| Ok::<_, AshError>(arguments["id"].clone()))
                            .argument("id", result("post").at("id")),
                    ),
            )
            .step(
                ash_step("count", |arguments, _| {
                    Ok::<_, AshError>(arguments["ids"].as_list().unwrap().len())
                })
                .with_argument(reactor::Argument::new("ids", result("posts"))),
            ),
    );
    assert_eq!(run(&reactor, map! { titles: list!["a", "b"] }).unwrap(), 2.into());
    assert_eq!(titles(), ["a", "b"]);
    let diagram = reactor.to_mermaid(MermaidOptions { expand: true, ..Default::default() });
    assert!(diagram.contains("post(Ash.Reactor.CreateStep)"), "{diagram}");
}

#[test]
fn templates_can_change_values() {
    let shout = input("title").map(|title: Value| Ok::<_, AshError>(format!("{title}!")));
    let step = create("post", Post).input("title", shout);
    let reactor = build(reactor::builder("map").input("title").step(step));
    let post = reactor::run(&reactor, map! { title: "Title" }, ()).unwrap();
    assert_eq!(post.field("title"), "Title!".into());
}
