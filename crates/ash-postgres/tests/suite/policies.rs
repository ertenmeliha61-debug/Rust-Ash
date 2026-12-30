//! Policies are filters, which must never let more through than they say.

use crate::needs_database;
use crate::support::*;
use ash::prelude::*;
use ash::resource::{AuthorizeWith, BulkStrategy};
use ash_postgres::Postgres;

domain! { pub Notes; authorization { authorize :by_default }  resources { allow_unregistered? true } }

resource! {
    pub Note, domain: Notes, data_layer: Postgres, authorizers: [PolicyAuthorizer];
    postgres { table "policies_notes" }
    attributes {
        uuid_primary_key :id
        attribute :text, :string, public?: true
        attribute :owner, :string, public?: true
        attribute :hidden, :boolean, public?: true
        attribute :level, :integer, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
        update :raise_level { accept []  change atomic_update(:level, expr(level + 1)) }
        read :untranslated
    }
    policies {
        policy action_type(:create) { authorize_if always() }
        policy action(:untranslated) {
            authorize_if expr(string_position(text, ^actor(:name)) == 0 or owner == "nobody")
        }
        policy action([:read, :update, :raise_level, :destroy]) {
            forbid_if expr(hidden == true)
            forbid_if expr(level > ^actor(:level))
            authorize_if expr(owner == ^actor(:name))
        }
    }
}

fn actor(name: &str, level: i32) -> Opts {
    opts! { actor: map! { name: name, level: level } }
}
fn texts(result: Result<ash::page::Results>) -> Vec<Value> {
    let mut texts: Vec<Value> =
        result.unwrap().into_records().iter().map(|note| note.value("text")).collect();
    texts.sort();
    texts
}

#[test]
fn policies_decide_which_records_are_found_and_written() {
    needs_database!();
    create_table(Note);
    let create = |text: &str, owner: Value, hidden: Value, level: Value| {
        let input = map! { text: text, owner: owner, hidden: hidden, level: level };
        ash::create_input(Note, input, opts! { authorize: false }).unwrap()
    };
    let visible = create("visible", "ada".into(), false.into(), 1.into());
    let hidden = create("hidden", "ada".into(), true.into(), 1.into());
    let high = create("high", "ada".into(), false.into(), 9.into());
    // Whether these are hidden is not known, which does not let them pass.
    let unknown = create("unknown", "ada".into(), Value::Nil, 1.into());
    let no_level = create("no level", "ada".into(), false.into(), Value::Nil);
    let other = create("other", "bob".into(), false.into(), 1.into());
    let nobody = create("nobody", Value::Nil, false.into(), 1.into());

    assert_eq!(texts(ash::read(Note, actor("ada", 5))), ["visible".into()]);
    assert_eq!(texts(ash::read(Note, actor("bob", 5))), ["other".into()]);
    assert!(texts(ash::read(Note, actor("eve", 5))).is_empty());
    // Whatever else is asked for.
    let everything = Query::new(Note).filter(expr!(true or hidden == true or not (level == 100)));
    assert_eq!(texts(ash::read(everything, actor("ada", 5))), ["visible".into()]);
    assert_eq!(ash::count(Note, actor("ada", 5)).unwrap(), 1);
    assert_eq!(ash::list(Note, "text", actor("ada", 5)).unwrap(), ["visible".into()]);

    for note in [&hidden, &high, &unknown, &no_level, &other, &nobody] {
        let result = ash::update_input(note, map! { text: "x" }, actor("ada", 5));
        assert_eq!(result.unwrap_err().class(), ErrorClass::Forbidden, "{note:?}");
        let raised = Changeset::for_update(note, "raise_level", (), actor("ada", 5));
        assert_eq!(ash::update(raised, ()).unwrap_err().class(), ErrorClass::Forbidden, "{note:?}");
        assert_eq!(ash::destroy(note, actor("ada", 5)).unwrap_err().class(), ErrorClass::Forbidden);
    }
    let raised = Changeset::for_update(&visible, "raise_level", (), actor("ada", 5));
    assert_eq!(ash::update(raised, ()).unwrap()["level"], 2.into());

    let options = |opts: Opts| opts.return_records(true).return_errors(true);
    let updated = ash::bulk_update(Note, "update", map! { text: "bulk" }, options(actor("ada", 5)));
    assert_eq!(updated.records.unwrap().len(), 1);
    let destroyed = ash::bulk_destroy(Note, "destroy", (), options(actor("bob", 5)));
    assert_eq!(destroyed.records.unwrap().len(), 1);
    let left = ash::read(Note, opts! { authorize: false });
    let left = texts(left);
    assert_eq!(left, ["bulk", "hidden", "high", "no level", "nobody", "unknown"].map(Value::from));
}

#[test]
fn a_policy_without_a_translation_is_an_error() {
    needs_database!();
    let query = Query::new(Note).for_read("untranslated", (), actor("ada", 1));
    let error = ash::read(query, ()).unwrap_err();
    assert!(error.to_string().contains("can not translate"), "{error}");
}

resource! {
    pub Team, domain: Notes, data_layer: Postgres;
    postgres { table "policies_teams" }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    relationships { has_many :members, Member, public?: true }
    actions { defaults [:read, create: :*] }
}
resource! {
    pub Member, domain: Notes, data_layer: Postgres;
    postgres { table "policies_members" }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    relationships { belongs_to :team, Team, public?: true, attribute_public?: true }
    actions { defaults [:read, create: :*] }
}
resource! {
    pub Document, domain: Notes, data_layer: Postgres, authorizers: [PolicyAuthorizer];
    postgres { table "policies_documents" }
    attributes { uuid_primary_key :id  attribute :text, :string, public?: true }
    relationships { belongs_to :team, Team, public?: true, attribute_public?: true }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
        update :slowly { require_atomic? false  accept [:text] }
    }
    policies {
        policy action_type(:create) { authorize_if always() }
        policy action_type([:read, :update, :destroy]) {
            authorize_if expr(exists(team.members, name == ^actor(:name)))
        }
    }
}

#[test]
fn policies_about_related_records() {
    needs_database!();
    create_table(Team);
    create_table(Member);
    create_table(Document);
    let team = |name: &str| ash::create_input(Team, map! { name: name }, ()).unwrap();
    let (first, second) = (team("first"), team("second"));
    for (name, team) in [("ada", &first), ("bob", &second)] {
        let input = map! { name: name, team_id: team["id"].clone() };
        ash::create_input(Member, input, ()).unwrap();
    }
    let document = |team: &Record| {
        let input = map! { text: "a", team_id: team["id"].clone() };
        ash::create_input(Document, input, opts! { authorize: false }).unwrap()
    };
    let (own, other) = (document(&first), document(&second));

    let read = |name: &str| ash::read(Document, actor(name, 0)).unwrap().into_records();
    assert_eq!(read("ada"), std::slice::from_ref(&own));
    assert!(read("eve").is_empty());
    assert_eq!(ash::count(Document, actor("ada", 0)).unwrap(), 1);
    for action in ["update", "slowly"] {
        let update = |document: &Record| {
            let changeset =
                Changeset::for_update(document, action, map! { text: action }, actor("ada", 0));
            ash::update(changeset, ())
        };
        assert_eq!(update(&own).unwrap()["text"], action.into());
        assert_eq!(update(&other).unwrap_err().class(), ErrorClass::Forbidden);
    }
    let options = actor("ada", 0).return_records(true).return_errors(true);
    let updated = ash::bulk_update(Document, "update", map! { text: "b" }, options.clone());
    assert_eq!(updated.records.map(|records| records.len()), Some(1), "{:?}", updated.errors);
    assert_eq!(ash::destroy(&other, actor("ada", 0)).unwrap_err().class(), ErrorClass::Forbidden);
    let destroyed = ash::bulk_destroy(Document, "destroy", (), options);
    assert_eq!(destroyed.records.map(|records| records.len()), Some(1), "{:?}", destroyed.errors);
    assert_eq!(values(Document, "text"), ["a".into()]);

    // A path through two tables is a join.
    let query = Query::new(Member).filter(expr!(team.members.name == "ada"));
    assert_eq!(ash::read(query, ()).unwrap().into_records().len(), 1);
}

// Policies about related records and values of maps let exactly the same records through as in ETS.

macro_rules! crew {
    ($crew:ident, $sailor:ident, $data_layer:ident, [$($crews:tt)*], [$($sailors:tt)*]) => {
        resource! {
            pub $crew, domain: Notes, data_layer: $data_layer, authorizers: [PolicyAuthorizer];
            $($crews)*
            attributes {
                uuid_primary_key :id, writable?: true
                attribute :name, :string, public?: true
                attribute :secret, :boolean, public?: true
                attribute :level, :integer, public?: true
                attribute :shared, :atom, public?: true, constraints: [one_of: [true, false, :friends]]
                attribute :settings, :map, public?: true
            }
            relationships { has_many :sailors, $sailor, public?: true, destination_attribute: :crew_id }
            actions { defaults [:read, create: :*] }
            policies {
                policy always() { authorize_if expr(level < 5 or sailors.name == ^actor(:name)) }
            }
        }
        resource! {
            pub $sailor, domain: Notes, data_layer: $data_layer;
            $($sailors)*
            attributes {
                uuid_primary_key :id
                attribute :name, :string, public?: true
                attribute :banned, :boolean, public?: true
            }
            relationships { belongs_to :crew, $crew, public?: true, attribute_public?: true }
            actions { defaults [:read, create: :*] }
        }
    };
}
crew!(EtsCrew, EtsSailor, Ets, [ets { private? true }], [ets { private? true }]);
crew!(PostgresCrew, PostgresSailor, Postgres, [postgres { table "policies_crews" }],
    [postgres { table "policies_sailors" }]);

/// A resource on both data layers for each set of policies.
macro_rules! ships {
    ($($module:ident $table:literal { $($policy:tt)* })*) => {
        /// The name of the policies, and the resources on ETS and PostgreSQL.
        fn ships() -> Vec<(&'static str, Resource, Resource)> {
            vec![$((stringify!($module), $module::EtsShip.into(), $module::PostgresShip.into())),*]
        }
        $(mod $module {
            use super::*;
            ship!(EtsShip, EtsCrew, Ets, [ets { private? true }], { $($policy)* });
            ship!(PostgresShip, PostgresCrew, Postgres, [postgres { table $table }], { $($policy)* });
        })*
    };
}
macro_rules! ship {
    ($ship:ident, $crew:ident, $data_layer:ident, [$($section:tt)*], { $($policy:tt)* }) => {
        resource! {
            pub $ship, domain: Notes, data_layer: $data_layer, authorizers: [PolicyAuthorizer];
            $($section)*
            attributes {
                uuid_primary_key :id
                attribute :name, :string, public?: true
                attribute :size, :integer, public?: true
            }
            relationships {
                belongs_to :crew, $crew, public?: true, attribute_public?: true
                belongs_to :flagship, $ship, public?: true, attribute_public?: true
                has_many :fleet, $ship, public?: true, destination_attribute: :flagship_id
            }
            actions {
                defaults [:read, :destroy, create: :*, update: :*]
                update :slowly { require_atomic? false  accept [:size] }
                destroy :sink { require_atomic? false }
            }
            policies {
                policy action_type(:create) { authorize_if always() }
                policy action_type([:read, :update, :destroy]) { $($policy)* }
            }
        }
    };
}
ships! {
    not_secret "policies_ships_a" { forbid_if expr(crew.secret == true)  authorize_if always() }
    not_high "policies_ships_b" { authorize_if expr(not (crew.level > 5)) }
    not_known "policies_ships_c" { authorize_if expr(is_nil(crew.level) or crew.name == name) }
    same_sailor "policies_ships_d" {
        authorize_if expr(crew.sailors.name == ^actor(:name) and crew.sailors.banned == false)
    }
    not_banned "policies_ships_e" {
        forbid_if expr(exists(crew.sailors, name == ^actor(:name) and banned))
        authorize_if expr(not exists(crew, secret))
    }
    open_settings "policies_ships_f" {
        forbid_unless expr(crew.settings[:open])
        authorize_if always()
    }
    shared "policies_ships_g" { forbid_if expr(not crew.shared)  authorize_if always() }
    bigger_fleet "policies_ships_h" {
        authorize_if expr(exists(fleet, size > parent(size) and crew_id == parent(crew.id)))
        authorize_if expr(flagship.crew.level > 5)
    }
    own_crew "policies_ships_i" { authorize_if relates_to_actor_via([:crew, :sailors], field: :sailor) }
    enough_sailors "policies_ships_j" {
        forbid_if expr(count(crew.sailors, query: [filter: expr(banned)]) > 0)
        authorize_if expr(count(crew.sailors, query: [filter: expr(name != ^actor(:name))]) < 2)
    }
    big_fleet "policies_ships_k" {
        authorize_if expr(sum(fleet, field: :size) > size and size < 3)
        authorize_if expr(is_nil(max(fleet, field: :size)) and crew.level > 5)
    }
}

fn unauthorized() -> Opts {
    opts! { authorize: false }
}
/// Creates crews and their sailors. Returns the ids of the crews, and the sailor with the name of the
/// actor.
fn create_crews(crew: Resource, sailor: Resource) -> (Vec<Value>, Value) {
    let no = || Value::Nil;
    let settings = |open: Value| -> Value { map! { ("open"): open }.into() };
    let crews = [
        ("secret", true.into(), 9.into(), true.into(), settings(true.into())),
        ("open", false.into(), 1.into(), false.into(), settings(false.into())),
        ("friends", no(), 5.into(), Value::atom("friends"), settings("false".into())),
        ("unknown", no(), no(), no(), settings(no())),
        ("empty", false.into(), 7.into(), true.into(), no()),
    ];
    let mut ids = vec![];
    for (index, (name, secret, level, shared, settings)) in crews.into_iter().enumerate() {
        let input = map! {
            id: format!("6b2f5a0e-93c3-4a6f-8a52-00000000000{index}"), name: name,
            secret: secret, level: level, shared: shared, settings: settings,
        };
        ids.push(ash::create_input(crew, input, unauthorized()).unwrap().value("id"));
    }
    let mut actor = no();
    for (name, crew, banned) in [
        ("ada", 0, true.into()),
        ("bob", 0, false.into()),
        ("ada", 1, false.into()),
        ("ada", 2, no()),
        ("eve", 2, false.into()),
    ] {
        let input = map! { name: name, crew_id: ids[crew].clone(), banned: banned };
        let created = ash::create_input(sailor, input, unauthorized()).unwrap();
        if (name, crew) == ("ada", 1) {
            actor = created.into();
        }
    }
    (ids, actor)
}
/// Two ships for each crew, and one without a crew.
fn create_ships(ship: Resource, crews: &[Value]) {
    let mut last = Value::Nil;
    let crews = [&[Value::Nil], crews, crews].concat();
    for (index, crew) in crews.into_iter().enumerate() {
        let input = map! {
            name: format!("ship {index:02}"), size: index % 4, crew_id: crew,
            flagship_id: if index % 3 == 0 { Value::Nil } else { last.clone() },
        };
        last = ash::create_input(ship, input, unauthorized()).unwrap().value("id");
    }
}
fn all_ships(ship: Resource) -> Vec<Record> {
    ash::read(Query::new(ship).sort("name"), unauthorized()).unwrap().into_records()
}
fn names(records: &[Record]) -> Vec<String> {
    let mut names: Vec<String> =
        records.iter().map(|record| record.value("name").to_string()).collect();
    names.sort();
    names
}

/// The ships that each kind of action lets the actor see or write.
fn allowed_ships(ship: Resource, actor: &Opts) -> Vec<(&'static str, Vec<String>)> {
    let mut allowed = vec![];
    let read = |query: Query| names(&ash::read(query, actor.clone()).unwrap().into_records());
    allowed.push(("read", read(Query::new(ship))));
    assert_eq!(ash::count(ship, actor.clone()).unwrap(), allowed[0].1.len());

    // An error instead of a filter, for reads that find anything else.
    let found = ["ship 00", "ship 01", "ship 05"].map(|name| {
        let query = Query::new(ship).filter(expr!(name == ^name));
        let opts = actor.clone().authorize_with(AuthorizeWith::Error);
        match ash::read(query, opts) {
            Ok(records) => format!("{:?}", names(&records.into_records())),
            Err(error) => format!("{:?}", error.class()),
        }
    });
    allowed.push(("with errors", found.to_vec()));

    let one_by_one = |write: &dyn Fn(&Record) -> Result<()>| {
        let is_allowed = |record: &Record| match write(record) {
            Ok(()) => true,
            Err(error) => {
                assert_eq!(error.class(), ErrorClass::Forbidden, "{error}");
                false
            }
        };
        let ships = all_ships(ship);
        names(&ships.into_iter().filter(|record| is_allowed(record)).collect::<Vec<_>>())
    };
    let update = |action: &str, record: &Record| {
        let input = map! { size: record.value("size") };
        ash::update(Changeset::for_update(record, action, input, actor.clone()), ()).map(|_| ())
    };
    allowed.push(("update", one_by_one(&|record| update("update", record))));
    allowed.push(("update slowly", one_by_one(&|record| update("slowly", record))));
    let bulk = || actor.clone().return_records(true).return_errors(true);
    for (name, strategy, action) in [
        ("atomic", BulkStrategy::Atomic, "update"),
        ("atomic batches", BulkStrategy::AtomicBatches, "update"),
        ("stream", BulkStrategy::Stream, "slowly"),
    ] {
        let updated = ash::bulk_update(ship, action, map! {}, bulk().strategy(&[strategy]));
        allowed.push((name, names(&updated.records.unwrap_or_default())));
    }

    // These depend on what was destroyed before.
    let destroy = |action: &str, record: &Record| {
        ash::destroy(Changeset::for_destroy(record, action, (), actor.clone()), ()).map(|_| ())
    };
    let in_the_middle = all_ships(ship).len() / 2;
    let is_first =
        |record: &Record| record.value("name").to_string() < format!("ship {in_the_middle:02}");
    allowed.push((
        "destroy",
        one_by_one(&|record| match is_first(record) {
            true => destroy("destroy", record),
            false => destroy("sink", record),
        }),
    ));
    allowed.push(("left", names(&all_ships(ship))));
    allowed
}

#[test]
fn policies_about_related_records_mean_the_same_as_in_memory() {
    needs_database!();
    create_table(PostgresCrew);
    create_table(PostgresSailor);
    let (ets_crews, ets_actor) = create_crews(EtsCrew.into(), EtsSailor.into());
    let (postgres_crews, postgres_actor) = create_crews(PostgresCrew.into(), PostgresSailor.into());
    for (policies, ets, postgres) in ships() {
        create_table(postgres);
        let allowed = |ship: Resource, crews: &[Value], actor: &Value| {
            let actor = opts! { actor: map! { name: "ada", sailor: actor.clone() } };
            create_ships(ship, crews);
            let allowed = allowed_ships(ship, &actor);
            // Only what is left can be destroyed now.
            create_ships(ship, crews);
            let opts = actor.return_records(true).return_errors(true);
            let destroyed = ash::bulk_destroy(ship, "destroy", (), opts);
            (allowed, names(&destroyed.records.unwrap_or_default()), names(&all_ships(ship)))
        };
        let in_memory = allowed(ets, &ets_crews, &ets_actor);
        let in_sql = allowed(postgres, &postgres_crews, &postgres_actor);
        assert_eq!(in_memory, in_sql, "{policies}");

        let (_, read) = &in_sql.0[0];
        assert!((1..11).contains(&read.len()), "{policies} lets {read:?} through");
        for (how, names) in &in_sql.0[2..7] {
            assert_eq!(names, read, "{policies}: {how}");
        }
    }
}

/// Input about related records only finds what the actor may see of them.
#[test]
fn policies_of_related_records_apply_to_input() {
    needs_database!();
    resource! {
        pub Boat, domain: Notes, data_layer: Postgres;
        postgres { table "policies_boats" }
        attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
        relationships { belongs_to :crew, Yard, public?: true, attribute_public?: true }
        actions { defaults [:read, create: :*] }
    }
    resource! {
        pub Yard, domain: Notes, data_layer: Postgres, authorizers: [PolicyAuthorizer];
        postgres { table "policies_yards" }
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true
            attribute :owner, :string, public?: true
        }
        relationships { has_many :boats, Boat, public?: true, destination_attribute: :crew_id }
        actions { defaults [:read, create: :*] }
        policies {
            policy action_type(:create) { authorize_if always() }
            policy action_type(:read) { authorize_if expr(owner == ^actor(:name)) }
        }
    }
    create_table(Boat);
    create_table(Yard);
    for (name, owner) in [("north", "ada"), ("south", "bob")] {
        let yard = ash::create_input(Yard, map! { name: name, owner: owner }, unauthorized());
        let input = map! { name: name, crew_id: yard.unwrap().value("id") };
        ash::create_input(Boat, input, unauthorized()).unwrap();
    }
    ash::create_input(Boat, map! { name: "alone" }, unauthorized()).unwrap();
    let found = |filter: Map| {
        let query = Query::new(Boat).filter_input(filter);
        names(&ash::read(query, actor("ada", 0)).unwrap().into_records())
    };
    assert_eq!(found(map! { crew: map! { name: "north" } }), ["north"]);
    assert!(found(map! { crew: map! { name: "south" } }).is_empty());
    assert!(found(map! { crew: map! { name: map! { not_eq: "north" } } }).is_empty());
    assert!(found(map! { not: map! { crew: map! { name: "north" } } }).is_empty());
    assert!(found(map! { crew: map! { boats: map! { name: "south" } } }).is_empty());
    assert_eq!(found(map! { crew: map! { boats: map! { name: "north" } } }), ["north"]);
}

macro_rules! claim {
    ($name:ident, $data_layer:ident, $($section:tt)*) => {
        resource! {
            pub $name, domain: Notes, data_layer: $data_layer;
            $($section)*
            attributes {
                uuid_primary_key :id
                attribute :owner, :string, public?: true
                attribute :touched, :integer, public?: true
            }
            calculations {
                calculate :mine, :boolean, expr(owner == ^actor(:name)), public?: true
                calculate :of_tenant, :boolean, expr(owner == ^tenant()), public?: true
                calculate :owned_by, :boolean, expr(owner == ^arg(:name)) {
                    public? true  argument :name, :string, allow_expr?: true
                }
                calculate :foreign, :boolean, expr(not mine), public?: true
                calculate :also_mine, :boolean, expr(owned_by(name: ^actor(:name))), public?: true
            }
            identities { identity :owner, [:owner] }
            actions {
                defaults [:read, :destroy, create: :*, update: :*]
                create :put {
                    accept :*  upsert? true  upsert_identity :owner  upsert_fields [:touched]
                }
                create :put_mine {
                    accept :*  upsert? true  upsert_identity :owner  upsert_fields [:touched]
                    upsert_condition expr(mine)
                }
                update :touch {
                    accept []
                    change atomic_update(:touched, expr(if(also_mine, 1, if(of_tenant, 2, 3))))
                }
            }
        }
    };
}
claim!(EtsClaim, Ets, ets { private? true  transaction_group :claims });
claim!(PostgresClaim, Postgres, postgres { table "policies_claims" });

/// A write whose condition does not hold is an error.
#[track_caller]
fn matches_or_stale<T>(result: Result<T>) {
    if let Err(error) = result {
        assert!(error.has_kind(ErrorKind::StaleRecord), "{error}");
    }
}
/// Unlike the ones in queries, they are only told that when they are translated.
#[test]
fn calculations_in_writes_know_the_actor_and_the_tenant() {
    needs_database!();
    create_table(PostgresClaim);
    let owners = ["ada", "bob", "red"];
    let opts = || opts! { actor: map! { name: "ada" }, tenant: "red", authorize: false };
    let bulk = |strategy| opts().return_errors(true).strategy(&[strategy]);
    let inputs = || owners.map(|owner| map! { owner: owner, touched: 7 }).to_vec();
    let read = |claim: Resource| {
        let query = Query::new(claim).sort("owner");
        ash::read(query, unauthorized()).unwrap().into_records()
    };
    for claim in [Resource::from(EtsClaim), Resource::from(PostgresClaim)] {
        // What there is after an action, for records that nothing has touched before.
        let after = |act: &dyn Fn(Vec<Record>)| -> Vec<String> {
            for old in read(claim) {
                ash::destroy(&old, unauthorized()).unwrap();
            }
            for owner in owners {
                let input = map! { owner: owner, touched: 0 };
                ash::create_input(claim, input, unauthorized()).unwrap();
            }
            act(read(claim));
            let show = |record: &Record| {
                format!("{} {:?}", record.value("owner"), record.value("touched"))
            };
            read(claim).iter().map(show).collect()
        };
        for (condition, matches) in [
            (expr!(mine), ["ada"].as_slice()),
            (expr!(foreign), &["bob", "red"]),
            (expr!(of_tenant), &["red"]),
            (expr!(also_mine), &["ada"]),
            (expr!(owned_by(name: ^actor(:name))), &["ada"]),
        ] {
            let touched = owners.map(|owner| {
                let touched = if matches.contains(&owner) { 7 } else { 0 };
                format!("{owner} {touched}")
            });
            let update = after(&|records| {
                for record in records {
                    let changes = map! { touched: 7 };
                    let update = Changeset::for_update(&record, "update", changes, opts());
                    matches_or_stale(ash::update(update.filter(condition.clone()), ()));
                }
            });
            assert_eq!(update, touched, "{claim:?} update {condition:?}");
            let destroy = after(&|records| {
                for record in records {
                    let destroy = Changeset::for_destroy(&record, "destroy", (), opts());
                    matches_or_stale(ash::destroy(destroy.filter(condition.clone()), ()));
                }
            });
            let left = owners.iter().filter(|owner| !matches.contains(owner));
            let left: Vec<String> = left.map(|owner| format!("{owner} 0")).collect();
            assert_eq!(destroy, left, "{claim:?} destroy {condition:?}");
            let upsert = after(&|_| {
                for input in inputs() {
                    let opts = opts().upsert_condition(condition.clone());
                    let upsert = Changeset::for_create(claim, "put", input, opts);
                    matches_or_stale(ash::create(upsert, ()));
                }
            });
            assert_eq!(upsert, touched, "{claim:?} upsert {condition:?}");
            let upsert = after(&|_| {
                let opts = opts().upsert_condition(condition.clone());
                ash::bulk_create(inputs(), claim, "put", opts);
            });
            assert_eq!(upsert, touched, "{claim:?} bulk upsert {condition:?}");
        }
        let upsert = after(&|_| {
            ash::bulk_create(inputs(), claim, "put_mine", opts());
        });
        assert_eq!(upsert, ["ada 7", "bob 0", "red 0"], "{claim:?}");

        let values = ["ada 1", "bob 3", "red 2"];
        let update = after(&|records| {
            for record in records {
                ash::update(Changeset::for_update(&record, "touch", (), opts()), ()).unwrap();
            }
        });
        assert_eq!(update, values, "{claim:?}");
        for strategy in [BulkStrategy::Atomic, BulkStrategy::AtomicBatches] {
            let update = after(&|_| {
                let result = ash::bulk_update(claim, "touch", map! {}, bulk(strategy));
                assert!(result.errors.is_none_or(|errors| errors.is_empty()));
            });
            assert_eq!(update, values, "{claim:?} {strategy:?}");
        }
    }
}
