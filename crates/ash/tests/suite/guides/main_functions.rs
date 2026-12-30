//! The examples in the documentation of the module `Ash` (`lib/ash.ex`)

use super::*;
use crate::support::{see, seen};
use ash::can::{CanCheck, Checkable};
use ash::notifier::{Notification, Notifier};
use ash::page::PageOpts;
use ash::query::AggregateOpts;
use ash::resource::AggregateKind;

struct Seen;
impl Notifier for Seen {
    fn notify(&self, notification: &Notification) {
        see(format!("{:?}", notification.action_name().unwrap()));
    }
}

domain! {
    pub Accounts;
    resources {
        resource Organization {
            define :create_organization, action: :create
            define :read_organizations, action: :read
            define :update_organization, action: :update
        }
    }
}
resource! {
    pub Organization, domain: Accounts, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :status, :string, public?: true, default: "active"
        attribute :internal_status, :string, public?: true
        attribute :public, :boolean, default: false, public?: true
        attribute :owner_id, :integer, public?: true
    }
    actions { defaults [:read, create: :*, update: :*] }
    policies {
        bypass actor_attribute_equals(:role, :admin) { authorize_if always() }
        policy action_type(:read) {
            authorize_if expr(public == true)
            authorize_if expr(owner_id == ^actor(:id))
        }
        policy action(:create) { forbid_if always() }
        policy action(:update) { authorize_if expr(owner_id == ^actor(:id)) }
    }
    field_policies {
        field_policy_bypass :* { authorize_if actor_attribute_equals(:role, :admin) }
        field_policy :internal_status { forbid_if always() }
        field_policy :status { authorize_if expr(owner_id == ^actor(:id)) }
        field_policy [:name, :public, :owner_id] { authorize_if always() }
    }
}
resource! {
    pub User, domain: Guides, data_layer: Ets, simple_notifiers: [Seen];
    ets { private? true  transaction_group :guides_main }
    attributes {
        uuid_primary_key :id
        attribute :email, :string, public?: true
        attribute :archived, :boolean, default: false
    }
    identities { identity :unique_email, [:email] }
    calculations {
        calculate :age, :integer, expr(2024 - ^arg(:birth_year)) { argument :birth_year, :integer }
    }
    relationships { has_many :posts, Post { destination_attribute :author_id } }
    actions {
        defaults [:read, create: :*, update: :*]
        destroy :archive { soft? true  change set_attribute(:archived, true) }
    }
}
resource! {
    pub Post, domain: Guides, data_layer: Ets, simple_notifiers: [Seen];
    ets { private? true  transaction_group :guides_main }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :content, :string, public?: true
        attribute :published, :boolean, default: true, public?: true
        attribute :likes, :integer, public?: true
        attribute :view_count, :integer, public?: true
        attribute :author_id, :uuid, public?: true
    }
    calculations { calculate :content_length, :integer, expr(string_length(content)) }
    relationships {
        belongs_to :author, User { define_attribute? false }
        has_many :comments, Comment
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
        action :send_email, :atom { argument :email, :string  run |_, _| Ok(atom!("ok")) }
    }
}
resource! {
    pub Comment, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes { uuid_primary_key :id }
    relationships { belongs_to :post, Post }
    actions { defaults [:read] }
}
resource! {
    pub Pair, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes {
        attribute :first_key, :integer, primary_key?: true, allow_nil?: false
        attribute :second_key, :integer, primary_key?: true, allow_nil?: false
    }
    actions { defaults [:read] }
}

fn published() -> Query {
    Query::new(Post).filter(expr!(published == true))
}
fn seed() -> [Record; 3] {
    [("a", true, 1, 10), ("b", true, 4, 20), ("c", false, 10, 60)].map(
        |(title, published, likes, views)| {
            create(
                Post,
                map! { title: title, published: published, likes: likes, view_count: views },
            )
        },
    )
}

#[test]
fn aggregates() {
    seed();
    let aggregate = |query: Query, aggregates| ash::aggregate(query, aggregates, ()).unwrap();
    let count = || (atom!("count"), AggregateKind::Count, AggregateOpts::new());
    assert_eq!(aggregate(Query::new(Post), vec![count()]), map! { count: 3 });
    let avg = (atom!("avg_likes"), AggregateKind::Avg, AggregateOpts::new().field("likes"));
    assert_eq!(aggregate(Query::new(Post), vec![avg, count()]), map! { avg_likes: 5.0, count: 3 });
    let sum = (atom!("views"), AggregateKind::Sum, AggregateOpts::new().field("view_count"));
    assert_eq!(aggregate(published(), vec![sum]), map! { views: 30 });

    assert_eq!((ash::count(Post, ()).unwrap(), ash::count(published(), ()).unwrap()), (3, 2));
    assert!(ash::exists(Post, ()).unwrap());
    assert!(!ash::exists(published().filter(expr!(likes > 5)), ()).unwrap());
    assert_eq!(ash::first(Query::new(Post).sort("title"), "title", ()).unwrap(), "a".into());
    assert_eq!(ash::sum(Post, "view_count", ()).unwrap(), 90.into());
    let mut titles = ash::list(Post, "title", ()).unwrap();
    titles.sort();
    assert_eq!(titles, texts(["a", "b", "c"]));
    assert_eq!(ash::max(published(), "likes", ()).unwrap(), 4.into());
    assert_eq!(ash::min(Post, "view_count", ()).unwrap(), 10.into());
    assert_eq!(ash::avg(Post, "view_count", ()).unwrap(), 30.0.into());
}
#[test]
fn permissions() {
    let admin = || Value::from(map! { role: atom!("admin") });
    let user = |id: i64| Value::from(map! { role: atom!("user"), id: id });
    let can = |subject: Checkable, actor: Value| ash::can(subject, actor, ()).unwrap();
    assert!(!can((Organization, "create").into(), Value::Nil));
    assert!(can((Organization, "create").into(), admin()));
    // no logged in user. Will say `true` because the action is allowed, but will just be filtered
    assert!(can((Organization, "read").into(), Value::Nil));
    // check for permission to read or update a specific thing
    let mine = create(Organization, map! { name: "mine", owner_id: 1 });
    assert!(!can((&mine, "read").into(), Value::Nil));
    assert!(can((&mine, "read").into(), user(1)));
    assert!(!can((&mine, "update").into(), user(2)));
    assert!(can((&mine, "update").into(), user(1)));
    // Queries, changesets, and an action with input
    assert!(can(Query::new(Organization).for_read("read", (), ()).into(), user(1)));
    assert!(can(Changeset::for_update(&mine, "update", (), ()).into(), user(1)));
    let input = map! { name: "x" };
    assert!(can((Organization, "create", input).into(), admin()));

    // Code interfaces
    assert!(!Accounts::can_create_organization((), (), ()).unwrap());
    assert!(Accounts::can_create_organization(admin(), (), ()).unwrap());
    assert!(!Accounts::can_update_organization(user(2), &mine, (), ()).unwrap());
    assert!(Accounts::can_read_organizations((), (), ()).unwrap());
    let data = opts! { data: vec![mine.clone()] };
    assert!(!Accounts::can_read_organizations((), (), data).unwrap());

    let checks = || -> [CanCheck; 2] {
        [Checkable::from((Organization, "read")).into(), Checkable::from((&mine, "update")).into()]
    };
    assert!(ash::can_do_all(checks(), user(1), ()).unwrap());
    assert!(!ash::can_do_all(checks(), user(2), ()).unwrap());
    let each = ash::can_do_each(checks(), user(2), ()).unwrap();
    assert_eq!(each[1], Some(false));
}
#[test]
fn visible_fields() {
    let admin = || Value::from(map! { role: atom!("admin") });
    let user = || Value::from(map! { role: atom!("user"), id: 1 });
    let mine = create(Organization, map! { name: "mine", owner_id: 1 });
    let can_see = |fields: &[&str], actor: Value, opts: Opts| {
        ash::can_see_fields(Organization, actor, fields, opts).unwrap()
    };
    assert!(!can_see(&["internal_status"], user(), Opts::new()));
    let both = ["internal_status", "status"];
    assert!(ash::can_see_fields((Organization, "read"), admin(), &both, ()).unwrap());
    // only count fields visible on *every* record
    assert!(can_see(&["status"], user(), Opts::new()));
    assert!(!can_see(&["status"], user(), opts! { filter_is: false }));
    // evaluate record-dependent fields against a specific record
    assert!(ash::can_see_fields((&mine, "read"), user(), &["status"], ()).unwrap());
    let other = create(Organization, map! { owner_id: 2, public: true });
    assert!(!ash::can_see_fields((&other, "read"), user(), &["status"], ()).unwrap());
    let visible = ash::visible_fields(Organization, user(), &["name", "internal_status"], ());
    assert_eq!(visible.unwrap(), [(atom!("name"), true), (atom!("internal_status"), false)]);
}
#[test]
fn calculations_and_generic_actions() {
    let input = map! { email: "test@example.com" };
    let input = ActionInput::for_action(Post, "send_email", input, ());
    assert_eq!(ash::run_action(input, ()).unwrap(), atom!("ok").into());

    let post = create(Post, map! { content: "four" });
    let opts = opts! { record: post };
    assert_eq!(ash::calculate(Post, "content_length", opts).unwrap(), 4.into());
    let opts = opts! { args: map! { birth_year: 1990 } };
    assert_eq!(ash::calculate(User, "age", opts).unwrap(), 34.into());
}
#[test]
fn reading() {
    let [first, ..] = seed();
    assert_eq!(ash::get(Post, first["id"].clone(), ()).unwrap()["title"], "a".into());
    let user = create(User, map! { email: "user@example.com" });
    let by_email = ash::get(User, map! { email: "user@example.com" }, ()).unwrap();
    assert_eq!(by_email["id"], user["id"]);
    create(Pair, map! { first_key: 1, second_key: 2 });
    create(Pair, map! { first_key: 1, second_key: 3 });
    let pair = ash::get(Pair, map! { first_key: 1, second_key: 2 }, ()).unwrap();
    assert_eq!(pair["second_key"], 2.into());
    assert_eq!(ash::get_optional(Pair, map! { first_key: 9, second_key: 2 }, ()).unwrap(), None);

    assert_eq!(ash::read(Post, ()).unwrap().len(), 3);
    assert_eq!(ash::read(Query::new(Post).limit(2), ()).unwrap().len(), 2);
    assert_eq!(ash::unpaginated_read(Post, ()).unwrap().len(), 3);
    let with_title = |title: &str| Query::new(Post).filter(expr!(title == ^title));
    assert_eq!(ash::read_one(with_title("a"), ()).unwrap().unwrap()["title"], "a".into());
    assert_eq!(ash::read_one(with_title("x"), ()).unwrap(), None);
    assert!(ash::read_one(Post, ()).is_err());
    let by_title = Query::new(Post).sort("title");
    assert_eq!(ash::read_first(by_title, ()).unwrap().unwrap()["title"], "a".into());
    assert_eq!(ash::read_first(with_title("x"), ()).unwrap(), None);

    ash::update_input(&first, map! { title: "Updated Title" }, ()).unwrap();
    assert_eq!(ash::reload(&first, ()).unwrap()["title"], "Updated Title".into());
    let reloaded = ash::reload(&user, opts! { load: ["posts"] }).unwrap();
    assert_eq!(reloaded.related_list("posts").len(), 0);
}
#[test]
fn streams() {
    use ash::opts::StreamStrategy::*;

    resource! {
        pub Item, domain: Guides, data_layer: Ets;
        ets { private? true }
        attributes { uuid_primary_key :id  attribute :likes, :integer }
        actions {
            defaults [:read]
            read :offsets { pagination offset?: true, required?: false }
            read :nothing { prepare |query, _| { see("nothing"); query } }
            read :all { prepare after_action(|_, records, _| { see(format!("read {}", records.len())); Ok(records) })
                pagination keyset?: true, required?: false }
        }
    }
    for likes in 0..20 {
        create(Item, map! { likes: likes });
    }
    let stream = |opts: Opts| -> Result<Vec<Record>> { ash::stream(Item, opts)?.collect() };
    assert_eq!(stream(Opts::new()).unwrap().len(), 20);
    // Only what is needed is read
    let some = ash::stream(Item, opts! { action: "all", batch_size: 4 }).unwrap().take(6);
    assert_eq!(some.filter(Result::is_ok).count(), 6);
    assert_eq!(seen().len(), 2);
    let popular = Query::new(Item).filter(expr!(likes >= 10));
    let popular = ash::stream(popular, opts! { stream_with: Offset, batch_size: 5 }).unwrap();
    assert_eq!(popular.count(), 10);

    // By default, only keysets are supported
    assert!(stream(opts! { action: "offsets" }).is_err());
    let allowed = stream(opts! { action: "offsets", allow_stream_with: Offset, batch_size: 3 });
    assert_eq!(allowed.unwrap().len(), 20);
    assert!(stream(opts! { action: "nothing", allow_stream_with: Keyset }).is_err());
    seen();
    let all = stream(opts! { action: "nothing", allow_stream_with: FullRead, batch_size: 3 });
    assert_eq!((all.unwrap().len(), seen().len()), (20, 1));
}
#[test]
fn strict_loads_of_writes() {
    let user = create(User, map! { email: "a" });
    let input = || map! { title: "a", author_id: user["id"].clone() };
    let load = || load![title, author: [email]];
    for strict in [true, false] {
        let post =
            ash::create_input(Post, input(), opts! { load: load(), strict: strict }).unwrap();
        let updated = ash::update_input(&post, (), opts! { load: load(), strict: strict }).unwrap();
        for post in [post, updated] {
            let author = post.related("author").unwrap();
            assert!(author.is_selected("email"));
            assert_eq!(author.is_selected("archived"), !strict);
        }
    }
}
#[test]
fn loading() {
    let user = create(User, map! { email: "a" });
    let post = create(Post, map! { title: "a", author_id: user["id"].clone() });
    create(Comment, map! { post_id: post["id"].clone() });
    let loaded = ash::load(post.clone(), "comments", ()).unwrap();
    assert_eq!(loaded.related_list("comments").len(), 1);
    let loaded = ash::load(vec![post], ["author", "comments"], ()).unwrap();
    assert_eq!(loaded[0].related("author").unwrap()["email"], "a".into());
    let loaded = ash::load(user.clone(), load![posts: [comments]], ()).unwrap();
    assert_eq!(loaded.related_list("posts")[0].related_list("comments").len(), 1);
    // The loaded fields of a query
    let loaded = ash::load_query(user, Query::new(User).load("posts"), ()).unwrap();
    assert_eq!(loaded.related_list("posts").len(), 1);
}
#[test]
fn data_layer_queries() {
    seed();
    let query = Query::new(Post).sort("title").load("content_length");
    let read = ash::data_layer_query(query.clone(), ()).unwrap();
    let results = read.load(read.run(read.query.clone()).unwrap()).unwrap();
    assert_eq!(results.len(), 3);
    assert_eq!(results[0]["title"], "a".into());
    // When the query is paginated, it returns a page
    let query = query.page(PageOpts::new().limit(2).count(true));
    let read = ash::data_layer_query(query, ()).unwrap();
    let page = read.load(read.run(read.query.clone()).unwrap()).unwrap().into_page().unwrap();
    assert_eq!((page.results.len(), page.more), (2, true));
}
#[test]
fn writing() {
    let post = ash::create_input(Post, map! { title: "Hello World", content: "..." }, ()).unwrap();
    assert_eq!(post["title"], "Hello World".into());
    let changeset = Changeset::for_create(User, "create", map! { email: "John" }, ());
    let user = ash::create(changeset, ()).unwrap();
    assert_eq!(seen(), [":create"; 2]);
    let returned = || opts! { return_notifications: true };
    let changeset = Changeset::for_create(Post, "create", map! { title: "New Post" }, ());
    let (_, notifications) = ash::create_returning_notifications(changeset, returned()).unwrap();
    assert_eq!(notifications.len(), 1);

    let post = ash::update_input(&post, map! { title: "Updated Title" }, ()).unwrap();
    assert_eq!(post["title"], "Updated Title".into());
    let changeset = Changeset::for_update(&post, "update", map! { content: "New content" }, ());
    let (_, notifications) = ash::update_returning_notifications(changeset, returned()).unwrap();
    assert_eq!(notifications.len(), 1);
    assert_eq!(seen(), [":update"]);

    ash::destroy(Changeset::for_destroy(&user, "archive", (), ()), ()).unwrap();
    assert_eq!(ash::reload(&user, ()).unwrap()["archived"], true.into());
    let destroyed = ash::destroy(&post, opts! { return_destroyed: true }).unwrap().unwrap();
    assert_eq!(destroyed["title"], "Updated Title".into());
    let post = ash::create_input(Post, (), ()).unwrap();
    let (_, notifications) = ash::destroy_returning_notifications(&post, returned()).unwrap();
    assert_eq!(notifications.len(), 1);
}
#[test]
fn transactions() {
    let resources = [User::resource(), Post::resource()];
    let post = ash::transact(&resources[1..], || {
        let post = ash::create_input(Post, map! { title: "Hello" }, ())?;
        assert_eq!(seen(), [""; 0]);
        ash::update_input(&post, map! { content: "World" }, ())
    });
    assert_eq!(post.unwrap()["content"], "World".into());
    // They are sent if the transaction was successful
    assert_eq!(seen(), [":create", ":update"]);
    let post = ash::transact(&resources, || {
        let user = ash::create_input(User, map! { email: "John" }, ())?;
        ash::create_input(Post, map! { title: "Hello", author_id: user["id"].clone() }, ())
    });
    assert!(!post.unwrap()["author_id"].is_nil());
    seen();
    // Automatic rollback on error
    let error = ash::transact(&resources, || {
        ash::create_input(Post, map! { title: "Valid Post" }, ())?;
        Err::<(), _>("something went wrong".into())
    });
    assert!(error.unwrap_err().to_string().contains("something went wrong"));
    assert_eq!(ash::count(Post, ()).unwrap(), 2);
    assert_eq!(seen(), [""; 0]);
    let opts = opts! { return_notifications: true };
    let created = ash::transact_with(&resources, opts, || {
        ash::create_input(Post, map! { title: "Test" }, ())
    });
    let (post, notifications) = created.unwrap();
    assert_eq!((&post["title"], notifications.len()), (&"Test".into(), 1));
    assert_eq!(seen(), [""; 0]);
}
