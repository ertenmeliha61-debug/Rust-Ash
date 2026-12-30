//! `documentation/topics/resources/domains.md`, and `usage-rules/data_layers.md`

use super::*;
use ash::data_layer::mnesia::Mnesia;
use ash::resource::{Extension, SectionSpec};
use ash::types::{ConstraintKind, ConstraintSpec};

domain! {
    pub Tweets;

    resources {
        resource Tweet {
            // Define a function called `tweet` that uses the `:create` action on Tweet
            define :tweet, action: :create, args: [:text]
        }
        resource Comment {
            define :comment, action: :create, args: [:tweet_id, :text]
        }
    }
    execution {
        // Raise the default timeout for all actions in this domain from 30s to 60s
        timeout 60_000
    }
    authorization {
        // Disable using the `authorize: false` flag when calling actions
        authorize :always
    }
}
resource! {
    pub Tweet, domain: Tweets, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions {
        defaults [:read]
        create :create { accept [:text]  change relate_actor(:user) }
    }
    attributes { uuid_primary_key :id  attribute :text, :string, public?: true }
    relationships { belongs_to :user, User { domain Guides } }
    policies { policy always() { authorize_if actor_present() } }
}
resource! {
    pub Comment, domain: Tweets, data_layer: Ets;
    ets { private? true }
    actions {
        defaults [:read]
        create :create { accept [:text, :tweet_id]  change relate_actor(:user) }
    }
    attributes { uuid_primary_key :id  attribute :text, :string, public?: true }
    relationships {
        belongs_to :tweet, Tweet
        belongs_to :user, User { domain Guides }
    }
}
resource! {
    pub User, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes {
        uuid_primary_key :id
        attribute :is_admin, :boolean, default: false
        attribute :disabled, :boolean, default: false
    }
}

#[test]
fn code_interfaces() {
    let [user1, user2] = [(); 2].map(|()| create(User, map! {}));
    let tweet = Tweets::tweet("My first tweet!", (), opts! { actor: user1.clone() }).unwrap();
    let comment =
        Tweets::comment(&tweet["id"], "What a cool tweet!", (), opts! { actor: user2.clone() });
    let comment = comment.unwrap();
    assert_eq!(comment["tweet_id"], tweet["id"]);
    assert_eq!(comment["user_id"], user2["id"]);
}

#[test]
fn configuration() {
    let tweets = Tweets::domain();
    assert_eq!(tweets.dsl.timeout, Some(60_000));
    let error = Tweets::tweet("a", (), opts! { authorize: false }).unwrap_err();
    assert!(error.to_string().contains("authorize"), "{error}");
}

domain! {
    /// Everything that Ash does on its own has to work here, too.
    pub Strict;
    resources { resource Project  resource Todo  resource Label  resource TodoLabel }
    authorization { authorize :always  require_actor? true }
}
resource! {
    pub Project, domain: Strict, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, create: :*]
        update :update {
            primary? true
            require_atomic? false
            argument :todos, {:array, :map}
            change manage_relationship(:todos, type: :direct_control)
        }
        destroy :destroy { primary? true  require_atomic? false  change cascade_destroy(:todos) }
    }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    identities { identity :name, [:name], pre_check?: true }
    relationships {
        has_many :todos, Todo
        has_many :labels, Label { through [:todos, :labels] }
        has_many :same_name, Project { no_attributes? true  filter expr(name == parent(name)) }
    }
    aggregates {
        count :todo_count, :todos
        list :label_names, [:todos, :labels], :name
        exists :has_labels, :labels
        count :all_labels, Label
        max :longest, :todos, :title_length
    }
    calculations {
        calculate :summary, :string, expr(name <> ": " <> todo_count)
        calculate :busy, :boolean, expr(exists(todos, not done) and count(todos) > 1)
    }
    policies { policy always() { authorize_if always() } }
}
resource! {
    pub Todo, domain: Strict, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*]
        update :update {
            primary? true
            require_atomic? false
            argument :labels, {:array, :map}
            change manage_relationship(:labels, type: :append_and_remove, on_no_match: :create)
        }
        update :finish { accept []  change set_attribute(:done, true) }
    }
    attributes {
        uuid_primary_key :id, writable?: true
        attribute :title, :string, public?: true
        attribute :done, :boolean, default: false
    }
    relationships {
        belongs_to :project, Project { public? true }
        many_to_many :labels, Label {
            through TodoLabel
            source_attribute_on_join_resource :todo_id
            destination_attribute_on_join_resource :label_id
        }
    }
    calculations { calculate :title_length, :integer, expr(string_length(title)) }
    policies {
        policy action_type(:create) { authorize_if always() }
        policy action_type([:read, :update, :destroy]) { authorize_if expr(title != "secret") }
    }
}
resource! {
    pub Label, domain: Strict, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
}
resource! {
    pub TodoLabel, domain: Strict, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*] }
    relationships {
        belongs_to :todo, Todo, primary_key?: true, allow_nil?: false, public?: true
        belongs_to :label, Label, primary_key?: true, allow_nil?: false, public?: true
    }
}

#[test]
fn strict_domains() {
    let user = create(User, map! {});
    let me = || opts! { actor: user.clone() };
    assert!(ash::read(Project, ()).unwrap_err().has_kind(ErrorKind::DomainRequiresActor));

    let project = ash::create_input(Project, map! { name: "Ash" }, me()).unwrap();
    assert!(ash::create_input(Project, map! { name: "Ash" }, me()).is_err());
    let todos = list![map! { title: "a" }, map! { title: "bcd" }];
    let update = |input: Map| {
        ash::update(Changeset::for_update(&project, "update", input, me()), ()).unwrap()
    };
    let todos = update(map! { todos: todos }).related_list("todos");
    assert_eq!(todos.len(), 2);
    let labels = map! { labels: [map! { name: "urgent" }] };
    ash::update(Changeset::for_update(&todos[0], "update", labels, me()), ()).unwrap();

    for (name, expected) in [
        ("todo_count", Value::from(2)),
        ("label_names", list!["urgent"]),
        ("has_labels", true.into()),
        ("all_labels", 1.into()),
        ("longest", 3.into()),
        ("summary", "Ash: 2".into()),
        ("busy", true.into()),
    ] {
        let loaded = ash::load(project.clone(), name, me()).map(|project| project[name].clone());
        assert_eq!(loaded, Ok(expected), "{name}");
        let query = Query::new(Project).load(name).sort(name);
        assert_eq!(ash::read(query, me()).unwrap().len(), 1, "{name}");
    }
    for name in ["todos", "labels", "same_name"] {
        let loaded = ash::load(project.clone(), name, me()).unwrap();
        assert!(!loaded.related_list(name).is_empty(), "{name}");
    }
    for filter in [
        expr!(todos.title == "a" and labels.name == "urgent"),
        expr!(todo_count > 1 and busy),
        expr!(exists(Label, name == "urgent")),
    ] {
        assert_eq!(ash::count(Query::new(Project).filter(filter), me()).unwrap(), 1);
    }

    let result = ash::bulk_update(Todo, "finish", (), me().return_errors(true));
    assert!(result.is_success(), "{result:?}");
    assert!(
        ash::exists(Query::new(Todo).filter(expr!(project.name == "Ash" and done)), me()).unwrap()
    );
    ash::update(Changeset::for_update(&todos[0], "finish", (), me()), ()).unwrap();
    ash::destroy(&project, me()).unwrap();
    assert_eq!(ash::count(Todo, me()).unwrap(), 0);
}

/// Adds settings for an API to domains.
struct Graphql;
impl Extension for Graphql {
    fn name(&self) -> Atom {
        atom!("Graphql")
    }
    fn section_specs(&self) -> Vec<SectionSpec> {
        let authorize = ConstraintSpec::new("authorize?", ConstraintKind::Bool, "Use policies");
        vec![SectionSpec::new("graphql").option(authorize.default(true))]
    }
}
domain! {
    pub Graph, extensions: [Graphql];
    graphql {
        // Skip authorization for these resources
        authorize? false
    }
    resources { resource Node }
}
domain! { pub DefaultGraph, extensions: [Graphql]; }
resource! { pub Node, domain: Graph;  attributes { uuid_primary_key :id } }

#[test]
fn extensions() {
    let authorize = |domain: Domain| domain.section_option("graphql", "authorize?").cloned();
    assert_eq!(authorize(Graph::domain()), Some(false.into()));
    assert_eq!(authorize(DefaultGraph::domain()), Some(true.into()));
}

domain! {
    pub Guarded, extensions: [PolicyAuthorizer];

    resources { resource Secret }

    policies {
        // Add a bypass up front to allow administrators to do whatever they want
        bypass actor_attribute_equals(:is_admin, true) {
            authorize_if always()
        }
        // Forbid all access from disabled users
        policy actor_attribute_equals(:disabled, true) {
            forbid_if always()
        }
    }
}
resource! {
    pub Secret, domain: Guarded, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id }
    policies { policy action_type(:read) { authorize_if always() } }
}

#[test]
fn policies_of_domains() {
    let can_read = |is_admin: bool, disabled: bool| {
        let user = create(User, map! { is_admin: is_admin, disabled: disabled });
        ash::read(Secret, opts! { actor: user }).is_ok()
    };
    assert!(can_read(false, false));
    assert!(!can_read(false, true));
    assert!(can_read(true, true));
}

// Data layers

resource! {
    pub Stored, domain: Guides, data_layer: Mnesia;
    actions { defaults [:read, create: :*] }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
}
resource! {
    pub Address, data_layer: :embedded;
    attributes {
        attribute :street, :string
        attribute :city, :string
        attribute :state, :string
        attribute :zip, :string
    }
}
resource! { pub Unstored, domain: Guides;  attributes { uuid_primary_key :id } }

#[test]
fn data_layers() {
    let _running = crate::mnesia_data_layer::STORE.read();
    Mnesia::start(None, &[Stored::resource()]).unwrap();
    let name = ash::uuid::generate();
    ash::create_input(Stored, map! { name: &name }, ()).unwrap();
    let query = Query::new(Stored).filter(expr!(name == ^name));
    assert_eq!(ash::count(query, ()).unwrap(), 1);
    assert!(Address::resource().is_embedded());
    assert_eq!(Unstored::resource().data_layer().name(), "Ash.DataLayer.Simple");
}
