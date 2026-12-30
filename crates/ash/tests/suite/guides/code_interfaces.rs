//! `documentation/topics/resources/code-interfaces.md`, and `usage-rules/code_interfaces.md`

use super::*;
use ash::Scope;
use ash::page::PageOpts;
use std::cell::Cell;

domain! {
    pub Support;
    resources {
        resource Ticket {
            define :open_ticket, args: [:subject], action: :open, type: :create
        }
        resource Patient {
            namespace Patients

            define :create_patient, action: :create
            define :read_patients, action: :read

            // Only for this one
            define :archive, action: :archive, type: :update, namespace: PatientArchive
        }
    }
}
resource! {
    pub Ticket, domain: Support, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read]  create :open { accept [:subject] } }
    attributes { uuid_primary_key :id  attribute :subject, :string, public?: true }
    code_interface {
        // The action can be omitted because it matches the function name
        define :open, args: [:subject]
    }
}
resource! {
    pub Patient, domain: Support, data_layer: Ets;
    ets { private? true }
    actions {
        defaults [:read, create: :*]
        update :archive { accept []  change set_attribute(:archived, true) }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :archived, :boolean, default: false
    }
    code_interface {
        namespace Iface

        define :create, action: :create
        define :read, action: :read
    }
}

#[test]
fn on_domains_and_resources() {
    let subject = "My mouse won't click!";
    assert_eq!(Support::open_ticket(subject, (), ()).unwrap()["subject"], subject.into());
    assert_eq!(Ticket::open(subject, (), ()).unwrap()["subject"], subject.into());
    assert_eq!(read(Ticket, "subject"), texts([subject, subject]));
}

#[test]
fn namespaces() {
    let patient = SupportPatients::create_patient(map! { name: "Ann" }, ()).unwrap();
    PatientIface::create(map! { name: "Bob" }, ()).unwrap();
    assert_eq!(SupportPatients::read_patients((), ()).unwrap().len(), 2);
    assert_eq!(PatientIface::read((), ()).unwrap().len(), 2);
    let archived = SupportPatientArchive::archive(&patient, (), ()).unwrap();
    assert_eq!(archived["archived"], true.into());
}

domain! {
    pub Accounts;
    resources {
        resource User {
            define :register_user, action: :register, type: :create, args: [:username, :password]
            define :get_user, action: :read, get_by: [:id], default_options: [load: [:profile, :posts]]
            define :get_user_with_timestamp, action: :read, get_by: [:id] {
                default_options || {
                    REQUESTS.set(REQUESTS.get() + 1);
                    opts! {
                        load: ["profile"],
                        context: map! {
                            requested_at: Value::now(),
                            request_id: REQUESTS.get(),
                        }
                    }
                }
            }
            define :list_users, action: :read
            define :user_exists?, args: [:email], type: :action
            define_calculation :full_name, args: [:first_name, :last_name, {:optional, :separator}]
            // Or to take a record as an argument
            define_calculation :full_name_of, calculation: :full_name, args: [:_record]
            define_calculation :id_matches, args: [{:arg, :id}, {:ref, :id}]
            define_calculation :id_matches_nothing,
                calculation: :id_matches, args: [{:arg, :id}, {:optional, {:ref, :id}}]
            define_calculation :active?, args: [:status]
        }
        resource Profile
        resource Post {
            define :list_posts, action: :read
            define :create_post, action: :create, args: [:special]
            define :update_post, action: :update
            define :archive_post, action: :archive, type: :update
            define :destroy_post, action: :destroy
            define :my_posts, type: :read
            define :send_newsletter, type: :action
        }
        resource Artist
        resource Follow {
            define :follow_artist, type: :create {
                action :follow

                // `artist` (from the custom input below) is a positional argument to the function
                args [:artist]

                // Make a custom input called `artist`, that is a union type
                custom_input :artist, :union {
                    // Allow passing either an artist or an artist_id
                    constraints types: [
                        artist: [type: :struct, constraints: [instance_of: Artist]],
                        artist_id: [type: :uuid]
                    ]
                    transform {
                        // Pass it to the action as `artist_id`
                        to :artist_id
                        // Extracting the value using this function
                        using |artist| {
                            let artist = artist.as_union().expect("it was cast");
                            match artist.type_name.as_str() {
                                "artist" => Ok(artist.value.field("id")),
                                _ => Ok(artist.value.clone()),
                            }
                        }
                    }
                }
            }
            define :follow_artist_with_type, type: :create {
                action :follow
                args [:artist]
                custom_input :artist, ArtistOrId {
                    transform { to :artist_id  using ArtistOrId::to_artist_id }
                }
            }
        }
    }
}
new_type! {
    pub ArtistOrId, subtype_of: :union, constraints: [
        types: [
            artist: [type: :struct, constraints: [instance_of: Artist]],
            artist_id: [type: :uuid]
        ]
    ]
}
impl ArtistOrId {
    fn to_artist_id(artist: Value) -> Result<Value> {
        let artist = artist.as_union().expect("it was cast");
        Ok(if artist.type_name == "artist" {
            artist.value.field("id")
        } else {
            artist.value.clone()
        })
    }
}

thread_local! {
    static REQUESTS: Cell<i64> = const { Cell::new(0) };
}

resource! {
    pub User, domain: Accounts, data_layer: Ets;
    ets { private? true }
    actions {
        defaults [:read]
        create :register { accept [:username, :password, :email, :status] }
        action :user_exists?, :boolean {
            argument :email, :string, allow_nil?: false

            run |input, _context| {
                let email = input.get_argument("email");
                ash::exists(Query::new(User).filter_input(map! { email: email }), ())
            }
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :username, :string, public?: true
        attribute :password, :string, public?: true
        attribute :email, :string, public?: true
        attribute :first_name, :string
        attribute :last_name, :string
        attribute :status, :atom, public?: true, default: :active
    }
    relationships { has_one :profile, Profile  has_many :posts, Post, destination_attribute: :author_id }
    multitenancy { strategy :context  global? true }
    calculations {
        calculate :full_name, :string, expr(first_name <> ^arg(:separator) <> last_name) {
            argument :separator, :string {
                allow_nil? false
                constraints [trim?: false]
                default " "
            }
        }
        calculate :id_matches, :boolean, expr(id == ^arg(:id)) { argument :id, :uuid }
        calculate :active?, :boolean, expr(status == :active)
    }
}
resource! {
    pub Profile, domain: Accounts, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id  attribute :bio, :string }
    relationships { belongs_to :user, User }
}
resource! {
    pub Post, domain: Accounts, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions {
        defaults [:read, :destroy, update: :*]
        default_accept :*
        create :create {
            argument :special, :atom, allow_nil?: false
            change set_attribute(:kind, ^arg(:special))
            change relate_actor(:author, allow_nil?: true)
        }
        update :archive { accept []  change set_attribute(:status, :archived) }
        read :my_posts {
            filter expr(author_id == ^actor(:id))
            pagination keyset?: true, required?: false
        }
        action :send_newsletter, :string {
            argument :subject, :string
            run |input, _context| Ok(input.get_argument("subject"))
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :kind, :atom
        attribute :status, :atom, default: :published
        attribute :published_at, :integer, public?: true
    }
    relationships { belongs_to :author, User }
    policies {
        policy action_type(:read) { authorize_if always() }
        policy action_type([:create, :action]) { authorize_if actor_present() }
        policy action_type([:update, :destroy]) { authorize_if expr(author_id == ^actor(:id)) }
    }
}
resource! {
    pub Artist, domain: Accounts, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id }
}
resource! {
    pub Follow, domain: Accounts, data_layer: Ets;
    ets { private? true }
    actions {
        defaults [:read]
        create :follow {
            argument :artist_id, :uuid, allow_nil?: false
            change set_attribute(:artist_id, ^arg(:artist_id))
        }
    }
    attributes { uuid_primary_key :id }
    relationships { belongs_to :artist, Artist }
}

fn user(name: &str) -> Record {
    let user = Accounts::register_user(name, "secret", map! { email: format!("{name}@x.y") }, ());
    user.unwrap()
}

#[test]
fn params_and_options() {
    let options = opts! { tenant: "organization_22" };
    let user = Accounts::register_user("zach", "secret", (), options.clone()).unwrap();
    assert_eq!(user.get_metadata("tenant"), Some(&"organization_22".into()));
    let input = map! { email: "a@b.c" };
    let user = Accounts::register_user("zach", "secret", input, options).unwrap();
    assert_eq!(
        [&user["username"], &user["password"], &user["email"]],
        [&"zach".into(), &"secret".into(), &"a@b.c".into()]
    );
}

#[test]
fn get_by_with_loads_and_filters() {
    let zach = user("zach");
    create(Profile, map! { user_id: zach["id"].clone(), bio: "Hi!" });
    create(Post, map! { author_id: zach["id"].clone(), title: "a" });

    let found = Accounts::get_user(&zach["id"], (), ()).unwrap();
    assert_eq!(found.related("profile").unwrap()["bio"], "Hi!".into());
    let options = opts! { load: load![posts: [author: [profile]]] };
    let found = Accounts::get_user(&zach["id"], (), options).unwrap();
    assert!(found.is_loaded("profile"));
    let author = found.related_list("posts")[0].related("author").unwrap().clone();
    assert!(author.related("profile").is_some());

    let with_status = |status: &str| {
        let status = Atom::new(status);
        let query = Query::new(User).filter(expr!(status == ^status));
        Accounts::get_user(&zach["id"], (), opts! { query: query })
    };
    assert!(with_status("active").is_ok());
    assert!(with_status("inactive").unwrap_err().find(ErrorKind::NotFound).is_some());
}

#[test]
fn default_options() {
    let zach = user("zach");
    let id = &zach["id"];
    let found = Accounts::get_user_with_timestamp(id, (), ()).unwrap();
    assert!(found.is_loaded("profile") && !found.is_loaded("posts"));
    let request = || {
        let query = Accounts::query_to_get_user_with_timestamp(id, (), ());
        query.context.get_name("request_id").cloned()
    };
    assert_ne!(request(), request());
    let context = opts! { context: map! { request_id: 0 }, load: ["posts"] };
    let query = Accounts::query_to_get_user_with_timestamp(id, (), context);
    assert_eq!(query.context.get_name("request_id"), Some(&0.into()));
    let loaded = ash::read_one(query, ()).unwrap().unwrap();
    assert!(loaded.is_loaded("profile") && loaded.is_loaded("posts"));
}

#[test]
fn calculations() {
    assert_eq!(
        Accounts::full_name("Jessie", "James", Some("-".into()), ()).unwrap(),
        "Jessie-James".into()
    );
    assert_eq!(Accounts::full_name("Jessie", "James", None, ()).unwrap(), "Jessie James".into());
    let user = create(User, map! { first_name: "Jessie", last_name: "James" });
    assert_eq!(Accounts::full_name_of(&user, ()).unwrap(), "Jessie James".into());

    let [a, b] = [(); 2].map(|()| ash::uuid::generate());
    assert_eq!(Accounts::id_matches(&a, &a, ()).unwrap(), true.into());
    assert_eq!(Accounts::id_matches(&a, &b, ()).unwrap(), false.into());
    assert_eq!(Accounts::id_matches_nothing(&a, Some(a.clone().into()), ()).unwrap(), true.into());
    assert_ne!(Accounts::id_matches_nothing(&a, None, ()).unwrap(), true.into());

    assert!(Accounts::active(atom!("active"), ()).unwrap());
    assert!(!Accounts::active(atom!("banned"), ()).unwrap());
}

#[test]
fn bulk_actions() {
    let me = user("zach");
    let as_me = || opts! { actor: me.clone() };
    let inputs = [map! { title: "Post 1" }, map! { title: "Post 2" }];
    let options = as_me().bulk_options(opts! { batch_size: 10, return_records: true });
    let result = Accounts::create_post_many(atom!("special"), inputs, options).unwrap();
    let posts = result.records.unwrap();
    assert_eq!(posts.len(), 2);
    assert!(posts.iter().all(|post| post["kind"] == atom!("special").into()));

    let by_me = Query::new(Post).filter(expr!(author_id == ^me["id"]));
    let result = Accounts::archive_post_many(by_me, (), as_me()).unwrap();
    assert!(result.is_success(), "{result:?}");
    assert_eq!(read(Post, "status"), [atom!("archived").into(), atom!("archived").into()]);
    let result = Accounts::destroy_post_many(posts, (), as_me()).unwrap();
    assert!(result.is_success(), "{result:?}");
    assert_eq!(read(Post, "title"), []);
}

#[test]
fn streams() {
    let me = user("zach");
    for title in ["a", "b"] {
        create(Post, map! { title: title, author_id: me["id"].clone() });
    }
    create(Post, map! { title: "c" });
    let posts = Accounts::my_posts_stream((), opts! { actor: me }).unwrap();
    let mut titles: Vec<Value> = posts.map(|post| post.unwrap()["title"].clone()).collect();
    titles.sort();
    assert_eq!(titles, texts(["a", "b"]));
}

#[test]
fn changesets_as_options() {
    let me = user("zach");
    let changeset = Changeset::new(Post).force_change_attribute("published_at", 7);
    let options = opts! { changeset: changeset, actor: me };
    let post = Accounts::create_post(atom!("special"), map! { title: "a" }, options).unwrap();
    assert_eq!([&post["published_at"], &post["title"]], [&7.into(), &"a".into()]);
}

#[test]
fn queries_as_options() {
    let author = user("zach");
    create(Profile, map! { user_id: author["id"].clone() });
    for number in 0..12 {
        let status = if number < 11 { atom!("published") } else { atom!("draft") };
        let author = author["id"].clone();
        create(Post, map! { published_at: number, status: status, author_id: author });
    }
    let query =
        Query::new(Post).filter(expr!(status == :published)).sort("-published_at").limit(10);
    let options = opts! { query: query, load: load![author: profile] };
    let posts = Accounts::list_posts((), options).unwrap();
    let numbers: Vec<Value> = posts.iter().map(|post| post["published_at"].clone()).collect();
    assert_eq!(numbers, (1..11).rev().map(Value::from).collect::<Vec<_>>());
    assert!(posts[0].related("author").unwrap().related("profile").is_some());

    let options = opts! { query: Query::build(Post, &kw! {
        filter: kw! { status: atom!("published") }, sort: kw! { published_at: atom!("desc") }, limit: 1
    }) };
    assert_eq!(Accounts::list_posts((), options).unwrap()[0]["published_at"], 10.into());
    let page = Accounts::list_posts((), opts! { page: PageOpts::new().limit(5) }).unwrap();
    assert_eq!(page.into_page().unwrap().results.len(), 5);
}

#[test]
fn custom_inputs() {
    let artist = create(Artist, map! {});
    for follow in [
        Accounts::follow_artist(&artist, (), ()),
        Accounts::follow_artist(&artist["id"], (), ()),
        Accounts::follow_artist_with_type(&artist, (), ()),
        Accounts::follow_artist_with_type(&artist["id"], (), ()),
    ] {
        assert_eq!(follow.unwrap()["artist_id"], artist["id"]);
    }
    assert!(Accounts::follow_artist("nobody", (), ()).is_err());
}

#[test]
fn predicates() {
    user("alice");
    if !Accounts::user_exists("alice@x.y", (), ()).unwrap() {
        panic!("she does");
    }
    assert!(!Accounts::user_exists("bob@x.y", (), ()).unwrap());
    assert!(Accounts::user_exists((), (), ()).is_err());
    assert!(Accounts::can_user_exists((), "alice@x.y", (), ()).unwrap());
    let input = Accounts::input_to_user_exists("alice@x.y", (), ());
    assert_eq!(ash::run_action(input, ()).unwrap(), true.into());
}

struct Session {
    user: Record,
}
impl Scope for Session {
    fn actor(&self) -> Option<Value> {
        Some(self.user.clone().into())
    }
    fn context(&self) -> Option<Map> {
        Some(map! { shared: map! { locale: "en" } })
    }
}

#[test]
fn checks() {
    let [me, other] = ["zach", "tobey"].map(user);
    let special = || atom!("special");
    let post = Accounts::create_post(special(), (), opts! { actor: me.clone() }).unwrap();
    assert!(Accounts::can_create_post(&me, special(), (), ()).unwrap());
    assert!(!Accounts::can_create_post((), special(), (), ()).unwrap());
    let input = map! { title: "New Post" };
    assert!(Accounts::can_create_post(&me, special(), input, opts! { log: true }).unwrap());
    assert!(Accounts::can_update_post(&me, &post, (), ()).unwrap());
    assert!(!Accounts::can_update_post(&other, &post, (), ()).unwrap());
    assert!(!Accounts::can_destroy_post(&other, &post, (), opts! { log: true }).unwrap());

    let scope = || opts! { scope: Session { user: me.clone() } };
    assert!(Accounts::can_create_post((), special(), (), scope()).unwrap());
    let post = Accounts::create_post(special(), map! { title: "new" }, scope()).unwrap();
    assert_eq!(post["author_id"], me["id"]);
}

#[test]
fn subjects() {
    let me = user("zach");
    let as_me = || opts! { actor: me.clone() };
    let query = Accounts::query_to_list_posts((), as_me());
    create(Post, map! { title: "Hello" });
    let query = query.filter(expr!(title == "Hello"));
    assert_eq!(read(query, "title"), texts(["Hello"]));

    let changeset =
        Accounts::changeset_to_create_post(atom!("special"), map! { title: "Hello" }, as_me());
    assert!(changeset.valid);
    assert_eq!(changeset.get_attribute("title"), "Hello".into());
    let post = ash::create(changeset, ()).unwrap();
    assert_eq!(post["author_id"], me["id"]);
    let changeset = Accounts::changeset_to_update_post(&post, map! { title: "Bye" }, as_me());
    assert_eq!(ash::update(changeset, ()).unwrap()["title"], "Bye".into());

    let input = Accounts::input_to_send_newsletter(map! { subject: "Weekly digest" }, as_me());
    assert_eq!(input.get_argument("subject"), "Weekly digest".into());
    assert_eq!(ash::run_action(input, ()).unwrap(), "Weekly digest".into());
}
