//! Filters over relationships to another data layer, which are read first, mean the same as within a
//! single data layer.

use crate::support::clear;
use ash::data_layer::{DataLayer, DlQuery, DlResult, Feature, LateralJoinLink};
use ash::filter::Filter;
use ash::prelude::*;
use ash::query::QueryCalculation;
use ash::resource::SectionSpec;
use ash::sort::Sort;
use ash::{AshError, Expr};

domain! {
    pub Archive;
    authorization { authorize :when_requested }
    resources { allow_unregistered? true }
}

/// An [`Ets`] that can only join its own resources, and refuses to look at others.
struct Island;
impl Island {
    /// Fails for a filter that is about records of another data layer.
    fn check(&self, expr: &Expr, resource: Resource) -> Result<(), AshError> {
        let follow = |mut current: Resource, path: &[Atom]| {
            for name in path {
                let relationship = current.relationship(*name).expect("the relationship exists");
                let joins = relationship.through.iter().map(|through| through.get());
                for resource in joins.chain([relationship.destination()]) {
                    if resource.data_layer().name() != self.name() {
                        return Err(AshError::unknown(format!("can not join {resource:?}")));
                    }
                }
                current = relationship.destination();
            }
            Ok(current)
        };
        let mut result = Ok(());
        expr.walk(&mut |expr| {
            let check = || match expr {
                Expr::Ref(reference) => {
                    follow(resource, &reference.relationship_path)?;
                    Ok(true)
                }
                Expr::Exists(exists) => {
                    let path = [&exists.at_path[..], &exists.path[..]].concat();
                    self.check(&exists.expr, follow(resource, &path)?)?;
                    Ok(false)
                }
                _ => Ok(true),
            };
            if result.is_err() {
                return false;
            }
            check().unwrap_or_else(|error| {
                result = Err(error);
                false
            })
        });
        result
    }
}
impl DataLayer for Island {
    fn name(&self) -> Atom {
        atom!("Island")
    }
    fn can(&self, resource: Resource, feature: Feature<'_>) -> bool {
        match feature {
            Feature::Join(other) => other.data_layer().name() == self.name(),
            Feature::LateralJoin(_) => false,
            feature => Ets.can(resource, feature),
        }
    }
    fn section_specs(&self) -> Vec<SectionSpec> {
        Ets.section_specs()
    }
    fn resource_to_query(&self, resource: Resource, domain: Option<Domain>) -> DlQuery {
        Ets.resource_to_query(resource, domain)
    }
    fn filter(&self, query: DlQuery, filter: &Filter, resource: Resource) -> DlResult<DlQuery> {
        if let Some(expression) = &filter.expression {
            self.check(expression, resource)?;
        }
        Ets.filter(query, filter, resource)
    }
    fn sort(&self, query: DlQuery, sort: &Sort, resource: Resource) -> DlResult<DlQuery> {
        Ets.sort(query, sort, resource)
    }
    fn limit(&self, query: DlQuery, limit: usize, resource: Resource) -> DlResult<DlQuery> {
        Ets.limit(query, limit, resource)
    }
    fn offset(&self, query: DlQuery, offset: usize, resource: Resource) -> DlResult<DlQuery> {
        Ets.offset(query, offset, resource)
    }
    fn set_context(&self, r: Resource, query: DlQuery, context: &Map) -> DlResult<DlQuery> {
        Ets.set_context(r, query, context)
    }
    fn add_calculations(
        &self,
        query: DlQuery,
        calculations: Vec<(QueryCalculation, Expr)>,
        resource: Resource,
    ) -> DlResult<DlQuery> {
        Ets.add_calculations(query, calculations, resource)
    }
    fn run_query(&self, query: DlQuery, resource: Resource) -> DlResult<Vec<Record>> {
        Ets.run_query(query, resource)
    }
    fn run_query_with_lateral_join(
        &self,
        query: DlQuery,
        records: &[Record],
        resource: Resource,
        path: &[LateralJoinLink],
    ) -> DlResult<Vec<Record>> {
        Ets.run_query_with_lateral_join(query, records, resource, path)
    }
    fn create(&self, resource: Resource, changeset: &Changeset) -> DlResult<Record> {
        Ets.create(resource, changeset)
    }
    fn destroy(&self, resource: Resource, changeset: &Changeset) -> DlResult<()> {
        Ets.destroy(resource, changeset)
    }
}

/// What others refer to. It is in `Ets`.
macro_rules! far {
    ($name:ident { $($attributes:tt)* } $($relationships:tt)*) => {
        resource! {
            pub $name, domain: Archive, data_layer: Ets;
            ets { private? true }
            attributes { uuid_primary_key :id, writable?: true, public?: true  $($attributes)* }
            relationships { $($relationships)* }
            actions { defaults [:read, create: :*] }
        }
    };
}
far!(Owner { attribute :name, :string, public?: true });
far!(Team {
    attribute :secret, :boolean, public?: true
    attribute :level, :integer, public?: true
    attribute :label, :string, public?: true
}
    belongs_to :owner, Owner { public? true  attribute_public? true }
    has_many :people, Person { destination_attribute :team_id }
);
far!(Person {
    attribute :age, :integer, public?: true
    attribute :label, :string, public?: true
    attribute :document_id, :uuid, public?: true
    attribute :hidden, :boolean, public?: true
}
    belongs_to :team, Team { public? true  attribute_public? true }
);
far!(Tag { attribute :name, :string, public?: true });
far!(FarLink { attribute :document_id, :uuid, public?: true  attribute :tag_id, :uuid, public?: true });

/// The same documents, in the data layer of everything else, and in one of its own.
macro_rules! documents {
    ($name:ident, $near_link:ident, $data_layer:ident) => {
        resource! {
            pub $near_link, domain: Archive, data_layer: $data_layer;
            ets { private? true }
            attributes {
                uuid_primary_key :id
                attribute :document_id, :uuid, public?: true
                attribute :tag_id, :uuid, public?: true
            }
            actions { defaults [:read, create: :*] }
        }
        resource! {
            pub $name, domain: Archive, data_layer: $data_layer, authorizers: [PolicyAuthorizer];
            ets { private? true }
            attributes {
                uuid_primary_key :id, writable?: true, public?: true
                attribute :number, :integer, public?: true
                attribute :archived, :boolean, public?: true
                attribute :count, :integer, public?: true
            }
            relationships {
                belongs_to :team, Team { public? true  attribute_public? true }
                belongs_to :parent, $name { public? true  attribute_public? true }
                has_many :children, $name { destination_attribute :parent_id }
                has_many :people, Person { destination_attribute :document_id }
                has_many :seen, Person {
                    destination_attribute :document_id
                    filter expr(hidden != true)
                }
                has_many :oldest, Person {
                    destination_attribute :document_id
                    sort [age: :desc, id: :asc]
                    limit 2
                }
                has_one :youngest, Person {
                    destination_attribute :document_id
                    from_many? true
                    sort [age: :asc, id: :asc]
                }
                has_many :everybody, Person { no_attributes? true }
                has_many :same_label, Person {
                    no_attributes? true
                    filter expr(age == parent(count))
                }
                many_to_many :tags, Tag {
                    through $near_link
                    source_attribute_on_join_resource :document_id
                    destination_attribute_on_join_resource :tag_id
                }
                many_to_many :far_tags, Tag {
                    through FarLink
                    source_attribute_on_join_resource :document_id
                    destination_attribute_on_join_resource :tag_id
                }
            }
            actions {
                defaults [:read, create: :*]
                read :not_secret
                read :only_secret
            }
            policies {
                policy action(:not_secret) {
                    forbid_if expr(team.secret == true)
                    authorize_if always()
                }
                policy action(:only_secret) { authorize_if expr(team.secret == true) }
                policy action_type(:create) { authorize_if always() }
            }
        }
    };
}
documents!(Together, TogetherLink, Ets);
documents!(Apart, ApartLink, Island);

fn create(resource: Resource, input: Map) -> Value {
    ash::create_input(resource, input, opts! { authorize: false }).unwrap()["id"].clone()
}
/// Creates the documents in both data layers. `links` are the tags.
fn document(input: Map, tags: &[&Value]) -> Value {
    let id = create(Together::resource(), input.clone());
    create(Apart::resource(), input.with("id", id.clone()));
    for tag in tags {
        for link in [TogetherLink::resource(), ApartLink::resource(), FarLink::resource()] {
            create(link, map! { document_id: id.clone(), tag_id: (*tag).clone() });
        }
    }
    id
}
fn numbers(query: Query) -> Result<Vec<i128>, AshError> {
    let action = query.action.is_some();
    let read = ash::read(query, opts! { authorize: action })?;
    let mut numbers: Vec<i128> =
        read.into_records().iter().map(|r| r["number"].as_int().unwrap()).collect();
    numbers.sort();
    Ok(numbers)
}
/// The documents that match in both data layers.
#[track_caller]
fn matching(filter: Expr) -> Vec<i128> {
    let expected = numbers(Together::query().filter(filter.clone())).unwrap();
    let apart = numbers(Apart::query().filter(filter.clone()));
    assert_eq!(apart.unwrap_or_else(|error| panic!("{filter:?}: {error}")), expected, "{filter:?}");
    expected
}

/// 1 has a secret team, 2 an open one, 3 one that says nothing, and 4 none.
fn teams() {
    let team = |secret: Option<bool>, level: Option<i64>, label: &str| {
        create(Team::resource(), map! { secret: secret, level: level, label: label })
    };
    let teams =
        [team(Some(true), Some(9), "a"), team(Some(false), Some(1), "b"), team(None, None, "c")];
    for (index, team) in teams.iter().enumerate() {
        document(map! { number: index as i64 + 1, team_id: team.clone() }, &[]);
    }
    document(map! { number: 4 }, &[]);
}

#[test]
fn unknown_is_not_false() {
    teams();
    assert_eq!(matching(expr!(team.secret == true)), [1]);
    assert_eq!(matching(expr!(not(team.secret == true))), [2]);
    assert_eq!(matching(expr!(not(team.label == "a"))), [2, 3]);
    assert_eq!(matching(expr!(not(team.label == "nothing"))), [1, 2, 3]);
    assert_eq!(matching(expr!(not(team.level > 5))), [2]);
    assert_eq!(matching(expr!(not team.secret)), [2]);
    assert_eq!(matching(expr!(not (team.secret == true and number == 1))), [2]);
    assert_eq!(matching(expr!(not (number == 1 and team.secret == true))), [2, 3, 4]);
    assert_eq!(matching(expr!(not (team.secret == true or number == 2))), [3, 4]);
    assert_eq!(matching(expr!((team.secret == true) == (number == 1))), [1, 2]);
}
#[test]
fn conditions_next_to_an_unrelated_exists() {
    teams();
    create(Tag::resource(), map! { name: "lockdown" });
    assert_eq!(matching(expr!(not (team.secret == true and exists(Tag, name == "lockdown")))), [2]);
    assert_eq!(matching(expr!(not (team.secret == true and exists(Tag, name == "no")))), [1, 2]);
    assert_eq!(matching(expr!((team.secret == true) == exists(Tag, name == "lockdown"))), [1]);
}
#[test]
fn records_without_a_related_one() {
    teams();
    assert_eq!(matching(expr!(is_nil(team.secret))), [3, 4]);
    assert_eq!(matching(expr!(not is_nil(team.secret))), [1, 2]);
    assert_eq!(matching(expr!(is_nil(team.label))), [4]);
    assert_eq!(matching(expr!(is_nil(team.level) and number > 3)), [4]);
    assert_eq!(matching(expr!(not exists(team, secret == true))), [2, 3, 4]);
    assert_eq!(matching(expr!(not exists(team, true))), [4]);
    assert_eq!(matching(expr!(exists(team, true) == false)), [4]);
    assert_eq!(matching(expr!(not (exists(team, secret == true) or number == 2))), [3, 4]);
}
#[test]
fn policies() {
    teams();
    for (action, expected) in [("not_secret", vec![2]), ("only_secret", vec![1])] {
        for resource in [Together::resource(), Apart::resource()] {
            let query = Query::new(resource).for_read(action, (), ());
            assert_eq!(numbers(query).unwrap(), expected, "{resource:?} {action}");
        }
    }
}
#[test]
fn conditions_about_many_records_are_about_the_same_one() {
    let person = |document: &Value, age: Option<i64>, label: &str| {
        let input = map! { document_id: document.clone(), age: age, label: label };
        create(Person::resource(), input);
    };
    let one = document(map! { number: 1 }, &[]);
    person(&one, Some(9), "m1");
    person(&one, Some(1), "m2");
    let two = document(map! { number: 2, archived: true }, &[]);
    person(&two, Some(1), "m1");
    person(&two, Some(9), "m2");
    let three = document(map! { number: 3 }, &[]);
    person(&three, None, "m3");
    document(map! { number: 4 }, &[]);

    assert_eq!(matching(expr!(people.age > 5)), [1, 2]);
    assert_eq!(matching(expr!(people.age > 5 and people.label == "m1")), [1]);
    assert_eq!(matching(expr!(people.age > 5 and number > 0 and people.label == "m1")), [1]);
    assert_eq!(matching(expr!(not(people.age > 5))), [1, 2]);
    assert_eq!(matching(expr!(not (people.age > 5) and people.label == "m1")), [2]);
    let mixed = expr!((people.age > 5 or archived == true) and people.label == "m1");
    assert_eq!(matching(mixed), [1, 2]);
    assert_eq!(matching(expr!(is_nil(people.age))), [3, 4]);
    assert_eq!(matching(expr!(exists(people, age > 5) and exists(people, label == "m1"))), [1, 2]);
    assert_eq!(matching(expr!(not exists(people, age > 5))), [3, 4]);
    // Somebody who is younger is enough, even when nobody knows whether it is archived.
    assert_eq!(matching(expr!(not (people.age > 5 and archived == true))), [1, 2]);
}

/// Any of many records can match, also inside of an `exists`.
#[test]
fn many_records_inside_of_exists() {
    let parent = document(map! { number: 1 }, &[]);
    let child = document(map! { number: 2, parent_id: parent }, &[]);
    for (age, label) in [(1, "young"), (9, "old"), (5, "between")] {
        let input = map! { document_id: child.clone(), age: age, label: label };
        create(Person::resource(), input);
    }
    for age in [1, 5, 9] {
        assert_eq!(matching(expr!(exists(children, people.age == ^age))), [1]);
    }
    assert_eq!(matching(expr!(exists(children, people.age > 5 and people.label == "old"))), [1]);
    assert_eq!(matching(expr!(exists(children, people.age > 5 and people.label == "young"))), []);
}

/// What can not be known is an error, and does not match anything it should not.
#[test]
fn filters_that_can_not_be_run() {
    let id = document(map! { number: 1, count: 5 }, &[]);
    create(Person::resource(), map! { document_id: id, age: 5 });
    let fails = |filter: Expr, text: &str| {
        let found = numbers(Apart::query().filter(filter.clone()));
        let error = found.expect_err(&format!("{filter:?}")).to_string();
        assert!(error.contains(text), "{error}");
    };
    fails(expr!(exists(same_label, true)), "its filter depends on the record");
    fails(expr!(not exists(same_label, true)), "its filter depends on the record");
    fails(expr!(people.age == count), "can not join");
    fails(expr!(not exists(people, age == parent(count))), "can not join");
    fails(expr!(exists(children, not exists(people, age == parent(count)))), "can not join");
    assert_eq!(numbers(Together::query().filter(expr!(people.age == count))).unwrap(), [1]);
}

/// Something that looks random, but is the same each time.
struct Random(u64);
impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 =
            self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % limit
    }
    fn pick<T: Clone>(&mut self, items: &[T]) -> T {
        items[self.below(items.len())].clone()
    }
    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
}
fn random_documents(random: &mut Random) {
    for resource in [
        Together::resource(),
        Apart::resource(),
        TogetherLink::resource(),
        ApartLink::resource(),
        FarLink::resource(),
        Owner::resource(),
        Team::resource(),
        Person::resource(),
        Tag::resource(),
    ] {
        clear(resource);
    }
    let owners: Vec<Value> =
        ["o1", "o2"].map(|name| create(Owner::resource(), map! { name: name })).to_vec();
    let maybe = |random: &mut Random, ids: &[Value]| match random.chance(70) {
        true => random.pick(ids),
        // An id that leads nowhere, or none.
        false if random.chance(20) => ash::uuid::generate_v7().into(),
        false => Value::Nil,
    };
    let mut teams = vec![];
    for _ in 0..4 {
        let input = map! {
            secret: random.pick(&[Some(true), Some(false), None]),
            level: random.pick(&[Some(1), Some(9), None]),
            label: random.pick(&[Some("x"), Some("y"), None]),
            owner_id: maybe(random, &owners),
        };
        teams.push(create(Team::resource(), input));
    }
    let tags: Vec<Value> = [Some("a"), Some("b"), None]
        .map(|name| create(Tag::resource(), map! { name: name }))
        .to_vec();
    let mut documents: Vec<Value> = vec![];
    for number in 0..10 {
        let known = documents.clone();
        let mut own: Vec<Value> = tags.iter().filter(|_| random.chance(40)).cloned().collect();
        if random.chance(15) {
            own.push(ash::uuid::generate_v7().into());
        }
        let input = map! {
            number: number,
            archived: random.pick(&[Some(true), Some(false), None]),
            count: random.pick(&[Some(1), Some(9), None]),
            team_id: maybe(random, &teams),
            parent_id: if known.is_empty() { Value::Nil } else { maybe(random, &known) },
        };
        documents.push(document(input, &own.iter().collect::<Vec<_>>()));
    }
    for _ in 0..12 {
        let input = map! {
            age: random.pick(&[Some(1), Some(9), None]),
            label: random.pick(&[Some("x"), Some("y"), None]),
            hidden: random.pick(&[Some(true), None]),
            document_id: maybe(random, &documents),
            team_id: maybe(random, &teams),
        };
        create(Person::resource(), input);
    }
}
fn random_condition(random: &mut Random, depth: usize) -> Expr {
    if depth > 0 && random.chance(70) {
        let mut next = || random_condition(random, depth - 1);
        let (left, right) = (next(), next());
        return match random.below(10) {
            0..3 => left.and(right),
            3..6 => left.or(right),
            6..9 => left.not(),
            _ => Expr::call("if", vec![left, right.clone(), right.not()]),
        };
    }
    random.pick(&[
        expr!(archived == true),
        expr!(archived),
        expr!(is_nil(count)),
        expr!(count > 5),
        expr!(parent.count > 5),
        expr!(children.archived == true),
        expr!(exists(children, count > 5)),
        expr!(team.secret == true),
        expr!(team.secret == true),
        expr!(team.secret),
        expr!(team.level > 5),
        expr!(is_nil(team.level)),
        expr!(team.label in ["x", "z"]),
        expr!((team.level > 5) == true),
        expr!(team.level > 5 or team.secret == true),
        expr!(exists(team, level > 5)),
        expr!(exists(team, is_nil(label))),
        expr!(team.owner.name == "o1"),
        expr!(is_nil(team.owner.name)),
        expr!(exists(team.owner, name == "o1")),
        expr!(team.people.age > 5),
        expr!(team.exists(people, age > 5)),
        expr!(people.age > 5),
        expr!(people.age > 5),
        expr!(people.label == "x"),
        expr!(is_nil(people.label)),
        expr!(people.team.secret == true),
        expr!(exists(people, age > 5)),
        expr!(exists(people, exists(team, secret == true))),
        expr!(exists(people.team, level > 5)),
        expr!(seen.age > 5),
        expr!(exists(seen, label == "x")),
        expr!(oldest.label == "x"),
        expr!(youngest.label == "x"),
        expr!(is_nil(youngest.age)),
        expr!(exists(everybody, label == "x")),
        expr!(everybody.label == "x"),
        expr!(is_nil(everybody.label)),
        expr!(parent.exists(everybody, label == "x")),
        expr!(exists(children.everybody, label == "x")),
        expr!(exists(tags, name == "b")),
        expr!(exists(tags, is_nil(name))),
        expr!(far_tags.name == "a"),
        expr!(is_nil(far_tags.name)),
        expr!(exists(far_tags, name == "b")),
        expr!(exists(parent.team, secret == true)),
        expr!(exists(parent, team.secret == true)),
        expr!(exists(parent, not(team.level > 5))),
        expr!(exists(children, people.age > 5 and people.label == "x")),
        expr!(exists(children.tags, name == "a")),
        expr!(parent.exists(team, level > 5)),
    ])
}
/// Whatever is asked, it makes no difference where the records are.
#[test]
fn random_filters_find_the_same_as_in_one_data_layer() {
    let mut random = Random(42);
    let mut found = 0;
    for _ in 0..4 {
        random_documents(&mut random);
        for _ in 0..60 {
            let depth = random.below(4);
            found += matching(random_condition(&mut random, depth)).len();
        }
    }
    assert!(found > 200, "{found}");
}
