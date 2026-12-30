//! `documentation/topics/resources/embedded-resources.md`

use super::*;
use ash::Subject;
use ash::resource::validation::Validation;
use ash::types::embedded;
use std::cell::RefCell;

// Simpler alternatives

typed_struct! {
    pub Address {
        field :street, :string, allow_nil?: false
        field :city, :string, allow_nil?: false
        field :state, :string, constraints: [max_length: 2]
        field :zip, :string, constraints: [match: r"^\d{5}$"]
    }
}
resource! {
    pub Place, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :typed, Address, public?: true
        attribute :address, :struct {
            public? true
            constraints fields: [
                street: [type: :string, allow_nil?: false],
                city: [type: :string, allow_nil?: false],
                state: [type: :string, constraints: [max_length: 2]],
                zip: [type: :string, constraints: [match: r"^\d{5}$"]]
            ]
        }
    }
}

#[test]
fn structs() {
    let create = |name: &str, address: Map| {
        let input = Map::new().with(name, address);
        ash::create_input(Place, input, ()).map(|place| place[name].clone())
    };
    let address = map! { street: "Main St", city: "Springfield", state: "IL", zip: "62701" };
    for name in ["typed", "address"] {
        let place = create(name, address.clone()).unwrap();
        assert_eq!(place.field("city"), "Springfield".into());
        assert!(create(name, address.clone().with("zip", "6270")).is_err());
        assert!(create(name, address.clone().with("state", "ILL")).is_err());
        assert!(create(name, map! { street: "Main St" }).is_err());
    }
}

// Embedded resources

thread_local! {
    /// The actions of embedded resources that ran.
    static CALLS: RefCell<Vec<Atom>> = const { RefCell::new(vec![]) };
}
/// Runs `f`, and returns the actions that it called.
fn calls<T>(f: impl FnOnce() -> T) -> (T, Vec<Atom>) {
    CALLS.take();
    let value = f();
    let mut calls = CALLS.take();
    calls.sort_by_key(|name| name.as_str());
    (value, calls)
}
fn record_call(changeset: Changeset, _: &Context) -> Changeset {
    changeset.after_action(|changeset, record| {
        CALLS.with_borrow_mut(|calls| calls.push(changeset.action.as_ref().unwrap().name));
        Ok(record)
    })
}

resource! {
    pub Profile, data_layer: :embedded;
    attributes {
        attribute :first_name, :string, public?: true
        attribute :last_name, :string, public?: true
    }
    validations { validate present([:first_name, :last_name], at_least: 1) }
    calculations {
        calculate :full_name, :string, concat([:first_name, :last_name], " ")
    }
    changes { change record_call, on: [:create, :update, :destroy] }
}
resource! {
    pub Sparse, data_layer: :embedded, embed_nil_values?: false;
    attributes {
        attribute :first_name, :string, public?: true
        attribute :last_name, :string, public?: true
    }
}
/// The value has to grow.
struct Increasing {
    field: Atom,
}
impl Validation for Increasing {
    fn validate(&self, changeset: SubjectRef<'_>, _: &Context) -> Result<()> {
        let changeset = changeset.as_changeset().expect("only used in updates");
        let (old, new) = (changeset.get_data(self.field), changeset.get_attribute(self.field));
        if new >= old {
            return Ok(());
        }
        Err(kw! { field: self.field, message: "must be increasing" }.into())
    }
}
resource! {
    pub Tag, data_layer: :embedded;
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :counter, :integer, public?: true
    }
    identities { identity :unique_name, [:name] }
    validations { validate {Increasing, field: :counter}, on: :update }
    changes { change record_call, on: [:create, :update, :destroy] }
}
resource! {
    pub Audited, data_layer: :embedded;
    attributes { attribute :owner, :string }
    changes {
        change |changeset, _context| {
            let owner = match embedded::source(&changeset.context) {
                Some(Subject::Changeset(user)) => user.get_attribute("name"),
                _ => Value::Nil,
            };
            changeset.force_change_attribute("owner", owner)
        }
    }
}
resource! {
    pub User, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions {
        defaults [:read, create: :*]
        update :update { primary? true  accept :*  require_atomic? false }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :profile, Profile {
            public? true
            constraints [load: [:full_name]]
        }
        attribute :profiles, {:array, Profile}, public?: true // You can also have an array of embeds
        attribute :sparse, Sparse, public?: true
        attribute :tag, Tag, public?: true
        attribute :tags, {:array, Tag}, public?: true
        attribute :owned, Audited, public?: true
    }
}

resource! {
    pub Quote, data_layer: :embedded, authorizers: [PolicyAuthorizer];
    attributes {
        attribute :text, :string, public?: true
        attribute :source, :string, public?: true
    }
    relationships { belongs_to :said_by, User { domain Guides  attribute_public? true } }
    policies {
        policy always() { authorize_if always() }
    }
    field_policies {
        field_policy [:source, :shouted] { authorize_if actor_present() }
        field_policy :* { authorize_if always() }
    }
    calculations { calculate :shouted, :string, expr(text <> "!"), public?: true }
}
resource! {
    pub Speech, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :quote, Quote { public? true  constraints [load: [:said_by, :shouted]] }
        attribute :quotes, {:array, Quote} {
            public? true
            constraints [items: [load: [:said_by, :shouted], sort: [:text]]]
        }
    }
}

fn update(user: &Record, input: Map) -> Result<Record> {
    ash::update(Changeset::for_update(user, "update", input, ()), ())
}
fn names(value: &Value) -> [Value; 2] {
    [value.field("first_name"), value.field("last_name")]
}

#[test]
fn editing() {
    let input = map! { profile: map! { first_name: "Zach", last_name: "Daniel" } };
    let user = ash::create_input(User, input, ()).unwrap();
    // Calculations are declared with a constraint
    assert_eq!(user["profile"].field("full_name"), "Zach Daniel".into());
    // A map is an update
    let user = update(&user, map! { profile: map! { first_name: "Tobey" } }).unwrap();
    assert_eq!(names(&user["profile"]), ["Tobey".into(), "Daniel".into()]);
    let nothing: Map = map! { first_name: (), last_name: () };
    let error = update(&user, map! { profile: nothing.clone() }).unwrap_err();
    assert!(error.to_string().contains("at least 1"), "{error}");
    // Records are used without validation
    let profile = Record::build(Profile::resource(), nothing);
    let user = update(&user, map! { profile: profile }).unwrap();
    assert_eq!(names(&user["profile"]), [Value::Nil, Value::Nil]);

    let input = map! { profiles: list![map! { first_name: "a" }, map! { last_name: "b" }] };
    let user = update(&user, input).unwrap();
    assert_eq!(user["profiles"].as_list().unwrap().len(), 2);
}

#[test]
fn relationships_and_policies() {
    let user = ash::create_input(User, map! { name: "Ada" }, ()).unwrap();
    let quote = || map! { text: "Hi", source: "a letter", said_by_id: user["id"].clone() };
    let input = map! { quote: quote(), quotes: list![quote()] };
    for write in [opts! { authorize: false }, opts! {}, opts! { actor: user.clone() }] {
        let speech = ash::create_input(Speech, input.clone(), write).unwrap();
        let quotes = |options: Opts| {
            let speech = ash::get(Speech, &speech["id"], options).unwrap();
            [speech["quote"].clone(), speech["quotes"].as_list().unwrap()[0].clone()]
        };
        for options in [opts! { actor: user.clone() }, opts! { authorize: false }] {
            for quote in quotes(options) {
                assert_eq!(quote.field("said_by").field("name"), "Ada".into());
                assert_eq!(quote.field("source"), "a letter".into());
                assert_eq!(quote.field("shouted"), "Hi!".into());
            }
        }
        for quote in quotes(opts! {}) {
            assert_eq!(quote.field("text"), "Hi".into());
            assert!(quote.field("source").is_forbidden_field(), "{quote:?}");
            assert!(quote.field("shouted").is_forbidden_field(), "{quote:?}");
        }
    }
}

#[test]
fn nil_values() {
    let name = map! { first_name: "Zach" };
    let input = map! { profile: name.clone(), sparse: name };
    let user = ash::create_input(User, input, ()).unwrap();
    let stored = |field: &str| {
        let attribute = User::resource().attribute(Atom::new(field)).unwrap();
        let (type_, constraints) = (&attribute.type_, &attribute.constraints);
        ash::types::dump_to_native(type_, user[field].clone(), constraints).unwrap()
    };
    assert_eq!(stored("profile"), map! { first_name: "Zach", last_name: () }.into());
    assert_eq!(stored("sparse"), map! { first_name: "Zach" }.into());
}

#[test]
fn actions_of_single_embeds() {
    let user = ash::create_input(User, map! {}, ()).unwrap();
    let profile = |name: &str| map! { profile: map! { first_name: name } };
    let (user, called) = calls(|| update(&user, profile("a")).unwrap());
    assert_eq!(called, ["create"]);
    let (user, called) = calls(|| update(&user, profile("b")).unwrap());
    assert_eq!(called, ["update"]);
    let (user, called) = calls(|| update(&user, map! { profile: () }).unwrap());
    assert_eq!(called, ["destroy"]);
    assert_eq!(user["profile"], Value::Nil);
}

#[test]
fn actions_of_array_embeds() {
    let user = ash::create_input(User, map! {}, ()).unwrap();
    let profiles = |names: &[&str]| {
        map! { profiles: names.iter().map(|name| map! { first_name: *name }).collect::<Value>() }
    };
    let (user, called) = calls(|| update(&user, profiles(&["a", "b"])).unwrap());
    assert_eq!(called, ["create", "create"]);
    let (_, called) = calls(|| update(&user, profiles(&["a"])).unwrap());
    assert_eq!(called, ["create", "destroy", "destroy"]);
}

#[test]
fn single_embeds_with_primary_keys() {
    let user = ash::create_input(User, map! {}, ()).unwrap();
    let tag = |tag: Map| map! { tag: tag };
    let (user, called) = calls(|| update(&user, tag(map! { counter: 1 })).unwrap());
    assert_eq!(called, ["create"]);
    let id = user["tag"].field("id");
    let same = map! { id: id.clone(), counter: 2 };
    let (user, called) = calls(|| update(&user, tag(same)).unwrap());
    assert_eq!(called, ["update"]);
    assert_eq!(user["tag"].field("counter"), 2.into());
    let error = update(&user, tag(map! { id: id.clone(), counter: 1 })).unwrap_err();
    assert!(error.to_string().contains("must be increasing"), "{error}");
    let (user, called) = calls(|| update(&user, tag(map! { counter: 1 })).unwrap());
    assert_eq!(called, ["create", "destroy"]);
    assert_ne!(user["tag"].field("id"), id);
    let record = Record::build(Tag::resource(), map! { id: ash::uuid::generate(), counter: 0 });
    let (user, called) = calls(|| update(&user, map! { tag: record }).unwrap());
    // The record is used as it is
    assert_eq!(called, ["destroy"]);
    assert_eq!(user["tag"].field("counter"), 0.into());
    let (_, called) = calls(|| update(&user, map! { tag: () }).unwrap());
    assert_eq!(called, ["destroy"]);
}

#[test]
fn array_embeds_with_primary_keys() {
    let tags = list![
        map! { name: "a", counter: 1 },
        map! { name: "b", counter: 1 },
        map! { name: "c", counter: 1 },
    ];
    let user = ash::create_input(User, map! { tags: tags }, ()).unwrap();
    let id = |index: usize| user["tags"].as_list().unwrap()[index].field("id");
    let tags =
        list![map! { id: id(1), counter: 2 }, map! { id: id(0), counter: 1 }, map! { name: "d" },];
    let (user, called) = calls(|| update(&user, map! { tags: tags }).unwrap());
    assert_eq!(called, ["create", "destroy", "update", "update"]);
    let names: Vec<Value> =
        user["tags"].as_list().unwrap().iter().map(|tag| tag.field("name")).collect();
    assert_eq!(names, texts(["b", "a", "d"]));
}

#[test]
fn identities() {
    let tags = list![map! { name: "a" }, map! { name: "a" }];
    let error = ash::create_input(User, map! { tags: tags }, ()).unwrap_err();
    assert!(error.to_string().contains("must be unique"), "{error}");
}

#[test]
fn the_source_changeset() {
    let user = ash::create_input(User, map! { name: "zach", owned: map! {} }, ()).unwrap();
    assert_eq!(user["owned"].field("owner"), "zach".into());
}
