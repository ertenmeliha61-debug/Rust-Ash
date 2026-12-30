//! Aggregates over resources without a relationship to them.

use super::*;
use crate::support::id;
use ash::sort::SortOrder::Desc;
use chrono::{DateTime, Utc};

domain! { pub UnrelatedDomain; resources { allow_unregistered? true } }

resource! {
    pub UnrelatedProfile, domain: UnrelatedDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :age, :integer, public?: true
        attribute :bio, :string, public?: true
        attribute :active, :boolean, default: true, public?: true
    }
    actions { defaults [:read, :destroy, create: :*, update: :*] }
    policies {
        policy action_type([:create, :update, :destroy]) { authorize_if always() }
        policy action_type(:read) { authorize_if always() }
    }
}
resource! {
    pub UnrelatedSecureProfile, domain: UnrelatedDomain, data_layer: Ets,
        authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :owner_id, :uuid, public?: true
    }
    actions { defaults [:read, :destroy, create: :*, update: :*] }
    policies {
        policy action_type([:create, :update, :destroy]) { authorize_if always() }
        policy action_type(:read) {
            authorize_if actor_attribute_equals(:role, :admin)
            authorize_if expr(owner_id == ^actor(:id))
        }
    }
}
resource! {
    pub UnrelatedNote, domain: UnrelatedDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes { uuid_primary_key :id  attribute :body, :string, public?: true }
    relationships { belongs_to :profile, UnrelatedProfile, public?: true }
    actions { defaults [:read, create: :*] }
    policies { policy always() { authorize_if always() } }
}
resource! {
    pub UnrelatedReport, domain: UnrelatedDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :author_name, :string, public?: true
        attribute :score, :integer, public?: true
        attribute :made_at, :utc_datetime, public?: true, default: Value::now, allow_nil?: false
    }
    calculations { calculate :shouted_title, :string, expr(title <> "!"), public?: true }
    actions { defaults [:read, create: :*] }
}
resource! {
    pub UnrelatedUser, domain: UnrelatedDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :age, :integer, public?: true
        attribute :role, :atom, public?: true, default: :user
    }
    policies { policy always() { authorize_if always() } }
    aggregates {
        count :same_name, UnrelatedProfile, public?: true, filter: expr(name == parent(name))
        count :active_profiles, UnrelatedProfile, public?: true, filter: expr(active == true)
        first :latest_report, UnrelatedReport, :title {
            filter expr(author_name == parent(name))
            sort made_at: :desc
            public? true
        }
        first :latest_report_shouted, UnrelatedReport, :shouted_title {
            filter expr(author_name == parent(name))
            sort made_at: :desc
            public? true
        }
        sum :total_score, UnrelatedReport, :score, public?: true,
            filter: expr(author_name == parent(name))
        exists :has_same_name, UnrelatedProfile, public?: true, filter: expr(name == parent(name))
        list :same_names, UnrelatedProfile, :name, public?: true,
            filter: expr(name == parent(name))
        max :max_age, UnrelatedProfile, :age, public?: true, filter: expr(name == parent(name))
        min :min_age, UnrelatedProfile, :age, public?: true, filter: expr(name == parent(name))
        avg :avg_age, UnrelatedProfile, :age, public?: true, filter: expr(name == parent(name))
        count :secure_profiles, UnrelatedSecureProfile, public?: true,
            filter: expr(name == parent(name))
    }
    calculations {
        calculate :summary, :string, expr("Found " <> type(same_name, :string) <> " profiles") {
            public? true
        }
        calculate :secure_summary, :string,
            expr("Found " <> type(secure_profiles, :string) <> " secure profiles"), public?: true
        calculate :inline_count, :integer,
            expr(count(UnrelatedProfile, filter: expr(name == parent(name)))), public?: true
        calculate :inline_latest, :string, expr(first(UnrelatedReport, field: :title, query: [
            filter: expr(author_name == parent(name)), sort: [made_at: :desc]
        ])), public?: true
        calculate :inline_total, :integer, expr(sum(UnrelatedReport, field: :score, query: [
            filter: expr(author_name == parent(name))
        ])), public?: true
        calculate :several, :map, expr(%{
            profiles: count(UnrelatedProfile, filter: expr(name == parent(name))),
            latest: first(UnrelatedReport, field: :title, query: [
                filter: expr(author_name == parent(name)), sort: [made_at: :desc]
            ]),
            total: sum(UnrelatedReport, field: :score, query: [
                filter: expr(author_name == parent(name))
            ])
        }), public?: true
    }
    actions { defaults [:read, create: :*] }
}

fn user(name: &str) -> Record {
    create(UnrelatedUser::resource(), map! { name: name })
}
fn profile(name: &str, age: i64, active: bool) -> Record {
    create(UnrelatedProfile::resource(), map! { name: name, age: age, active: active })
}
fn report(title: &str, author: &str, score: i64, hour: u32) {
    let made_at: DateTime<Utc> = format!("2024-01-01T{hour}:00:00Z").parse().unwrap();
    let input = map! { title: title, author_name: author, score: score, made_at: made_at };
    create(UnrelatedReport::resource(), input);
}
fn setup() -> [Record; 2] {
    profile("John", 25, true);
    profile("John", 30, true);
    profile("Jane", 28, true);
    profile("Bob", 35, false);
    report("John's First Report", "John", 85, 12);
    report("John's Latest Report", "John", 92, 13);
    report("Jane's Report", "Jane", 78, 14);
    [user("John"), user("Jane")]
}
/// Loads a field, with and without authorization.
#[track_caller]
fn assert_loads(user: &Record, field: &str, expected: impl Into<Value>) {
    let expected = expected.into();
    for authorize in [false, true] {
        let query = UnrelatedUser::query().filter(expr!(id == ^id(user))).load(field);
        let user = ash::read_one(query, opts! { authorize: authorize }).unwrap().unwrap();
        assert_eq!(user[field], expected, "{field}, authorize: {authorize}");
    }
}

#[test]
fn definitions() {
    let user = UnrelatedUser::resource();
    let count = user.aggregate("same_name").unwrap();
    assert!(!count.related() && count.relationship_path().is_empty());
    let target = ash::resource::AggregateTarget::Resource(UnrelatedProfile::resource().into());
    assert_eq!((&count.target, &count.kind), (&target, &AggregateKind::Count));
    let first = user.aggregate("latest_report").unwrap();
    assert_eq!((&first.kind, first.field), (&AggregateKind::First, Some(atom!("title"))));
    user.verify().unwrap();
    assert!(user.data_layer().can(user, ash::data_layer::Feature::AggregateUnrelated));
}

#[test]
fn every_kind_can_be_loaded() {
    let [john, jane] = setup();
    assert_loads(&john, "same_name", 2);
    assert_loads(&jane, "same_name", 1);
    // Aggregates over the same resource keep their own filters
    let query = UnrelatedUser::query().load(["same_name", "active_profiles"]);
    for user in ash::read(query, opts! { authorize: true }).unwrap() {
        let expected = if id(&user) == id(&john) { 2 } else { 1 };
        assert_eq!((&user["same_name"], &user["active_profiles"]), (&expected.into(), &3.into()));
    }
    assert_loads(&john, "latest_report", "John's Latest Report");
    assert_loads(&john, "latest_report_shouted", "John's Latest Report!");
    assert_loads(&john, "total_score", 177);
    assert_loads(&jane, "total_score", 78);
    assert_loads(&john, "has_same_name", true);
    assert_loads(&john, "same_names", list!["John", "John"]);
    assert_loads(&john, "min_age", 25);
    assert_loads(&john, "max_age", 30);
    assert_loads(&john, "avg_age", 27.5);
}

#[test]
fn nothing_matches() {
    let user = user("Unique");
    profile("Other", 1, false);
    assert_loads(&user, "same_name", 0);
    assert_loads(&user, "has_same_name", false);
    assert_loads(&user, "latest_report", ());
    assert_loads(&user, "same_names", list![]);
    let nobody = UnrelatedUser::query().filter(expr!(name == "NonExistent")).load("same_name");
    assert!(ash::read(nobody, ()).unwrap().is_empty());
}

#[test]
fn records_can_be_sorted_by_them() {
    setup();
    let query = UnrelatedUser::query().sort([("latest_report", Desc)]).load("latest_report");
    let titles: Vec<Value> =
        ash::read(query, ()).unwrap().iter().map(|user| user.value("latest_report")).collect();
    assert_eq!(titles, ["John's Latest Report".into(), "Jane's Report".into()]);
}

#[test]
fn calculations_use_them() {
    let [john, _] = setup();
    assert_loads(&john, "summary", "Found 2 profiles");
    assert_loads(&john, "inline_count", 2);
    assert_loads(&john, "inline_latest", "John's Latest Report");
    assert_loads(&john, "inline_total", 177);
    let several = map! { profiles: 2, latest: "John's Latest Report", total: 177 };
    assert_loads(&john, "several", several);
}

/// An aggregate over a query for another resource.
fn count_where(user: &Record, filter: Expr) -> Value {
    let options = AggregateOpts {
        resource: Some(UnrelatedProfile::resource()),
        query: Some(Box::new(UnrelatedProfile::query().filter(filter))),
        ..Default::default()
    };
    let query = UnrelatedUser::query().filter(expr!(id == ^id(user))).aggregate(
        "n",
        AggregateKind::Count,
        &[],
        options,
    );
    aggregated(&ash::read_one(query, ()).unwrap().unwrap(), "n")
}

#[test]
fn queries_can_have_them() {
    let input = map! { name: "Ann", age: 25 };
    let user = create(UnrelatedUser::resource(), input);
    for (name, age, bio) in [
        ("Ann", 25, "Bio contains Ann"),
        ("Ann", 30, "Different bio"),
        ("Ann", 20, "Young"),
        ("Other", 25, "Ann mentioned"),
    ] {
        create(UnrelatedProfile::resource(), map! { name: name, age: age, bio: bio });
    }
    let counts = [
        (expr!(name == parent(name) and age == parent(age)), 1),
        (expr!(name == parent(name) or contains(bio, parent(name))), 4),
        (expr!(name == parent(name) and age > parent(age)), 1),
        (expr!(name == parent(name) and (age < parent(age) or age > parent(age))), 2),
        (expr!(contains(bio, parent(name))), 2),
    ];
    for (filter, expected) in counts {
        assert_eq!(count_where(&user, filter.clone()), expected.into(), "{filter:?}");
    }

    setup();
    let latest = AggregateOpts {
        resource: Some(UnrelatedReport::resource()),
        query: Some(Box::new(
            UnrelatedReport::query()
                .filter(expr!(author_name == parent(name)))
                .sort([("made_at", Desc)]),
        )),
        ..of_field("shouted_title")
    };
    let query = UnrelatedUser::query().filter(expr!(name == "John")).aggregate(
        "latest",
        AggregateKind::First,
        &[],
        latest,
    );
    let john = ash::read_one(query, ()).unwrap().unwrap();
    assert_eq!(aggregated(&john, "latest"), "John's Latest Report!".into());
}

#[test]
fn policies_of_the_target_apply() {
    let admin = create(UnrelatedUser::resource(), map! { name: "Admin", role: atom!("admin") });
    let users = [user("User"), user("User")];
    for owner in users.iter().chain([&admin]) {
        let input = map! { name: owner.value("name"), owner_id: id(owner) };
        create(UnrelatedSecureProfile::resource(), input);
    }
    let load = |user: &Record, actor: &Record| {
        let query = UnrelatedUser::query()
            .filter(expr!(id == ^id(user)))
            .load(["secure_profiles", "secure_summary"]);
        ash::read_one(query, opts! { actor: actor, authorize: true }).unwrap().unwrap()
    };
    for user in &users {
        let user = load(user, user);
        assert_eq!(user["secure_profiles"], 1.into());
        assert_eq!(user["secure_summary"], "Found 1 secure profiles".into());
    }
    assert_eq!(load(&users[0], &admin)["secure_profiles"], 2.into());
    assert_eq!(load(&admin, &admin)["secure_profiles"], 1.into());
}

#[test]
fn filters_can_go_through_relationships_of_the_target() {
    let [ann, _] = [user("Ann"), user("Bob")];
    for name in ["Ann", "Nobody"] {
        let input = map! { body: "note", profile_id: id(&profile(name, 1, true)) };
        create(UnrelatedNote::resource(), input);
    }
    let filter = expr!(
        count(UnrelatedNote, query: [filter: expr(profile.name == parent(name))]) > 0
    );
    let query = UnrelatedUser::query().filter(filter);
    let found = ash::read(query, opts! { actor: &ann, authorize: true }).unwrap();
    assert_eq!(found.iter().map(id).collect::<Vec<_>>(), [id(&ann)]);
}
