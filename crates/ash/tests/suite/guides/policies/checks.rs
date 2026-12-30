//! Simple, filter and inline checks.

use super::*;

/// The actor has to be a user that is old enough.
struct ActorIsOldEnough;
impl SimpleCheck for ActorIsOldEnough {
    fn describe(&self) -> String {
        "actor is old enough".into()
    }
    fn matches(&self, actor: &Value, state: &PolicyState) -> Result<bool> {
        let user = actor.as_record().filter(|record| record.resource == User::resource());
        let Some(user) = user else { return Ok(false) };
        Ok(state.resource == Beer::resource() && user["age"] >= 21.into())
    }
}
resource! {
    pub Beer, domain: Guides, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions { action :drink, :string { run |_, _| Ok("cheers") } }
    attributes { uuid_primary_key :id }
    policies { policy action(:drink) { authorize_if ActorIsOldEnough } }
}

/// The description is derived from the filter.
struct ActorOverAgeLimit;
impl FilterCheck for ActorOverAgeLimit {
    fn filter(&self, actor: &Value, _: &PolicyState) -> Result<Expr> {
        Ok(expr!(age_limit <= ^actor.field("age")))
    }
}
resource! {
    pub Drink, domain: Guides, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :of_drinking_age {}
        read :up_to { argument :level, :integer }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :age_limit, :integer, public?: true
        attribute :public, :boolean, default: false, public?: true
        attribute :level, :integer, public?: true
    }
    policies {
        policy action(:of_drinking_age) { authorize_if ActorOverAgeLimit }
        policy action_type([:update, :destroy]) { authorize_if ActorOverAgeLimit }
        policy action(:up_to) {
            // Allow records with the attribute `public` set to true to be read
            authorize_if expr(public == true)
            // Allow records with the attribute `level` less than the value of the `level`
            // argument to the action to be read
            authorize_if expr(level <= ^arg(:level))
        }
    }
}

resource! {
    pub Person, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions {
        defaults [:read]
        read :restrictive_friends_of_ted { filter expr(friends.first_name == "ted") }
        read :friends_of_ted { filter expr(exists(friends, first_name == "ted")) }
    }
    attributes {
        uuid_primary_key :id
        attribute :first_name, :string
        attribute :last_name, :string
    }
    relationships {
        has_many :friendships, Friendship { destination_attribute :person_id }
        many_to_many :friends, Person {
            through Friendship
            join_relationship :friendships
            source_attribute_on_join_resource :person_id
            destination_attribute_on_join_resource :friend_id
        }
    }
}
resource! {
    pub Friendship, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    relationships {
        belongs_to :person, Person { primary_key? true  allow_nil? false }
        belongs_to :friend, Person { primary_key? true  allow_nil? false }
    }
}

#[test]
fn simple_checks() {
    let drink = |actor: Value| {
        ash::run_action(ActionInput::for_action(Beer, "drink", (), opts! { actor: actor }), ())
    };
    assert_eq!(drink(user(map! { age: 21 }).into()).unwrap(), "cheers".into());
    let error = assert_forbidden(drink(user(map! { age: 20 }).into()));
    assert!(report::report(&error).contains("authorize if: actor is old enough | ✘ | ⬇"));
    assert_forbidden(drink(map! { age: 30 }.into()));
}

#[test]
fn filter_checks() {
    let [lemonade, beer, whisky] = [("lemonade", 0), ("beer", 16), ("whisky", 18)]
        .map(|(name, age_limit)| create(Drink, map! { name: name, age_limit: age_limit }));
    let query = || Query::new(Drink::resource()).for_read("of_drinking_age", (), ());
    let actor = user(map! { age: 17 });
    assert_eq!(visible(query(), "name", &actor), texts(["beer", "lemonade"]));

    // For updates and destroys they apply to the data before the action is run.
    let update = |drink: &Record, age_limit: i32| {
        ash::update_input(drink, map! { age_limit: age_limit }, opts! { actor: &actor })
    };
    update(&lemonade, 21).unwrap();
    let error = assert_forbidden(update(&whisky, 0));
    let text = report::report(&error);
    assert!(text.contains("ActorOverAgeLimit | age_limit <= 17"), "{text}");
    ash::destroy(&beer, opts! { actor: &actor }).unwrap();
    assert_forbidden(ash::destroy(&whisky, opts! { actor: &actor }));
}

#[test]
fn inline_checks() {
    for (name, public, level) in [("a", true, 9), ("b", false, 1), ("c", false, 3)] {
        create(Drink, map! { name: name, public: public, level: level });
    }
    let query =
        |level: i32| Query::new(Drink::resource()).for_read("up_to", map! { level: level }, ());
    assert_eq!(visible(query(1), "name", Value::Nil), texts(["a", "b"]));
    assert_eq!(visible(query(3), "name", Value::Nil), texts(["a", "b", "c"]));
}

#[test]
fn exists() {
    let person =
        |first, last| create(Person, map! { first_name: first, last_name: last })["id"].clone();
    let befriend = |person: &Value, friend: &Value| {
        create(Friendship, map! { person_id: person.clone(), friend_id: friend.clone() });
    };
    let (ted, lasso) = (person("ted", "dansen"), person("ted", "lasso"));
    let mary = person("mary", "dansen");
    // Friends with Ted Dansen himself, and with a Ted and a Dansen
    let (one, both) = (person("one", "x"), person("both", "x"));
    befriend(&one, &ted);
    befriend(&both, &lasso);
    befriend(&both, &mary);
    let read = |action, filter| {
        let query = Query::new(Person::resource()).for_read(action, (), ()).filter(filter);
        read_sorted(query, "first_name")
    };
    let restrictive = read("restrictive_friends_of_ted", expr!(friends.last_name == "dansen"));
    assert_eq!(restrictive, texts(["one"]));
    let either = read("friends_of_ted", expr!(exists(friends, last_name == "dansen")));
    assert_eq!(either, texts(["both", "one"]));
}

/// Whether the actor owns the record. `custom` says whether records without an owner count as not
/// owned.
struct Owned {
    custom: bool,
}
impl FilterCheck for Owned {
    fn opts(&self) -> Keyword {
        kw! { custom: self.custom }
    }
    fn filter(&self, _: &Value, _: &PolicyState) -> Result<Expr> {
        Ok(expr!(owner.id == ^actor(:id)))
    }
    fn reject(&self, _: &Value, _: &PolicyState) -> Result<Option<Expr>> {
        let or_missing = || expr!(not (owner.id == ^actor(:id)) or is_nil(owner.id));
        Ok(self.custom.then(or_missing))
    }
}
resource! {
    pub Bottle, domain: Guides, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions { defaults [:read]  read :of_others {} }
    attributes { uuid_primary_key :id  attribute :name, :string }
    relationships { belongs_to :owner, User }
    policies {
        policy action(:read) { forbid_if (Owned { custom: false })  authorize_if always() }
        policy action(:of_others) { forbid_if (Owned { custom: true })  authorize_if always() }
    }
}

#[test]
fn the_opposite_of_a_filter() {
    let [own, other] = [(), ()].map(|_| user(map! {}));
    create(Bottle, map! { name: "own", owner_id: own["id"].clone() });
    create(Bottle, map! { name: "other", owner_id: other["id"].clone() });
    create(Bottle, map! { name: "nobody" });
    let names = |action: &str| {
        let query = Query::new(Bottle::resource()).for_read(action, (), ());
        visible(query, "name", &own)
    };
    // `not (nil == 1)` is `nil`, so the bottle without an owner is missing.
    assert_eq!(names("read"), texts(["other"]));
    assert_eq!(names("of_others"), texts(["nobody", "other"]));
}
