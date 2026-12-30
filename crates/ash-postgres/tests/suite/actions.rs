//! Actions on resources of different shapes.

use crate::needs_database;
use crate::support::*;
use ash::data_layer::{self, DataLayer, Feature, LockType, TransactionOutcome, TransactionReason};
use ash::prelude::*;
use ash::resource::change::{AtomicChange, BatchItem, Change};
use ash::resource::{BulkStrategy, UpsertFields};
use ash::sort::SortOrder;
use ash::types::Atomic;
use ash_postgres::Postgres;
use std::time::Duration;

domain! { pub Blog; resources { allow_unregistered? true } }

resource! {
    pub Post, domain: Blog, data_layer: Postgres;
    postgres { table "actions_posts" }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true, allow_nil?: false
        attribute :score, :integer, public?: true, default: 0, constraints: [min: 0]
        attribute :secret, :string, public?: true, select_by_default?: false
        timestamps()
    }
    calculations {
        calculate :shout, :string, expr(string_downcase(title) <> "!")
        // There is no translation for this one.
        calculate :parts, {:array, :string}, expr(string_split(title, " "))
        calculate :author_name, :string, expr(author.name)
    }
    relationships {
        belongs_to :author, Author, public?: true
        has_many :comments, Comment, public?: true
    }
    identities { identity :unique_title, [:title], message: "is used already" }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
        read :paged { pagination keyset?: true, offset?: true, countable: true, required?: false }
        update :score { accept []  change atomic_update(:score, expr(score + 1)) }
    }
}
resource! {
    pub Author, domain: Blog, data_layer: Postgres;
    postgres { table "actions_authors" }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions { defaults [:read, create: :*] }
}
resource! {
    pub Comment, domain: Blog, data_layer: Postgres;
    postgres { table "actions_comments" }
    attributes {
        uuid_primary_key :id
        attribute :likes, :integer, public?: true
    }
    relationships { belongs_to :post, Post, public?: true, attribute_public?: true }
    actions { defaults [:read, create: :*] }
}

/// The tables are shared by the tests of this file, so each one uses its own titles.
fn create_tables() {
    static CREATED: std::sync::Once = std::sync::Once::new();
    CREATED.call_once(|| {
        create_table(Post);
        create_table(Author);
        create_table(Comment);
    });
}
fn post(title: &str) -> Record {
    ash::create_input(Post, map! { title: title }, ()).unwrap()
}
fn titled(prefix: &str) -> Query {
    Query::new(Post).filter(expr!(string_starts_with(title, ^prefix)))
}
fn titles(records: impl IntoIterator<Item = Record>) -> Vec<String> {
    records.into_iter().map(|record| record.get_as("title").unwrap()).collect()
}

#[test]
fn a_record_from_its_creation_to_its_end() {
    needs_database!();
    create_tables();
    let post = post("hello");
    assert_eq!((&post["title"], &post["score"]), (&"hello".into(), &0.into()));
    let read = || ash::read(titled("hello"), ()).unwrap().into_records();
    assert_eq!(read(), std::slice::from_ref(&post));

    let changed = ash::update_input(&post, map! { score: 5 }, ()).unwrap();
    assert_eq!(changed["score"], 5.into());
    assert!(changed["updated_at"] > post["updated_at"]);
    assert_eq!(changed["inserted_at"], post["inserted_at"]);
    // Nothing changes, so the time stays.
    let same = ash::update_input(&changed, map! { score: 5 }, ()).unwrap();
    assert_eq!(same["updated_at"], changed["updated_at"]);

    ash::destroy(&changed, ()).unwrap();
    assert!(read().is_empty());
    let error = ash::update_input(&changed, map! { score: 6 }, ()).unwrap_err();
    assert!(error.has_kind(ErrorKind::StaleRecord), "{error}");
}

#[test]
fn only_selected_attributes_are_read() {
    needs_database!();
    create_tables();
    ash::create_input(Post, map! { title: "select", secret: "x" }, ()).unwrap();
    let read = |query: Query| ash::read(query, ()).unwrap().into_records().pop().unwrap();
    let post = read(titled("select"));
    assert!(post["secret"].is_not_loaded());
    let post = read(titled("select").select(&["secret"]));
    assert!(post["title"].is_not_loaded() && !post["id"].is_not_loaded());
    assert_eq!(post["secret"], "x".into());
}

#[test]
fn calculations_are_loaded_sorted_and_filtered_by() {
    needs_database!();
    create_tables();
    let author = ash::create_input(Author, map! { name: "Ada" }, ()).unwrap();
    for title in ["Calc B", "Calc A"] {
        let input = map! { title: title };
        let changeset = Changeset::for_create(Post, "create", input, ())
            .force_change_attribute("author_id", author["id"].clone());
        ash::create(changeset, ()).unwrap();
    }
    let query = titled("Calc").load(["shout", "parts", "author_name"]).sort("shout");
    let posts = ash::read(query, ()).unwrap().into_records();
    assert_eq!(titles(posts.clone()), ["Calc A", "Calc B"]);
    assert_eq!(posts[0]["shout"], "calc a!".into());
    assert_eq!(posts[0]["parts"], list!["Calc", "A"]);
    assert_eq!(posts[0]["author_name"], "Ada".into());

    let found = titled("Calc").filter(expr!(shout == "calc b!"));
    assert_eq!(titles(ash::read(found, ()).unwrap()), ["Calc B"]);
    let sorted = titled("Calc").sort((expr!(string_length(title)), SortOrder::Desc)).sort("-title");
    assert_eq!(titles(ash::read(sorted, ()).unwrap()), ["Calc B", "Calc A"]);
    for query in [titled("Calc").filter(expr!(parts == ["Calc"])), titled("Calc").sort("parts")] {
        assert!(ash::read(query, ()).is_err());
    }
}

#[test]
fn filters_on_related_records_read_them_first() {
    needs_database!();
    create_tables();
    let (first, second) = (post("Related 1"), post("Related 2"));
    for (post, likes) in [(&first, 1), (&second, 5)] {
        let input = map! { post_id: post["id"].clone(), likes: likes };
        ash::create_input(Comment, input, ()).unwrap();
    }
    let query = titled("Related").filter(expr!(exists(comments, likes > 2)));
    assert_eq!(titles(ash::read(query, ()).unwrap()), ["Related 2"]);
    let query = titled("Related").filter(expr!(not exists(comments, likes > 2)));
    assert_eq!(titles(ash::read(query, ()).unwrap()), ["Related 1"]);
    let query = Query::new(Comment).filter(expr!(post.title == "Related 1"));
    assert_eq!(ash::read(query, ()).unwrap().into_records().len(), 1);
    let post = ash::load(first, ["comments"], ()).unwrap();
    assert_eq!(post.related_list("comments").len(), 1);
}

#[test]
fn pages_and_streams() {
    needs_database!();
    create_tables();
    let expected: Vec<String> = (0..25).map(|index| format!("Page {index:02}")).collect();
    expected.iter().for_each(|title| {
        post(title);
    });
    let query = || titled("Page").sort("title").for_read("paged", (), ());
    let mut found = vec![];
    let options = ash::page::PageOpts { limit: Some(10), count: Some(true), ..Default::default() };
    let first = ash::read(query(), opts! { page: options }).unwrap();
    let mut page = first.page().unwrap().clone();
    assert_eq!(page.count, Some(25));
    loop {
        found.extend(titles(page.results.clone()));
        if !page.more {
            break;
        }
        page = ash::page(&page, ash::page::PageRequest::Next).unwrap();
    }
    assert_eq!(found, expected);
    let streamed = ash::stream(titled("Page"), opts! { batch_size: 7 }).unwrap();
    let streamed: Result<Vec<Record>> = streamed.collect();
    assert_eq!(streamed.unwrap().len(), 25);
}

#[test]
fn values_that_can_not_be_stored_are_errors_of_the_input() {
    needs_database!();
    create_tables();
    let create = |input: Map| ash::create_input(Post, input, ());
    let error = create(map! { title: "Large", score: 1i128 << 64 }).unwrap_err();
    assert!(error.to_string().contains("score: is out of range for a bigint"), "{error}");
    assert_eq!(error.class(), ErrorClass::Invalid);
    let error = create(map! { title: "a\0b" }).unwrap_err();
    assert!(error.to_string().contains("title: PostgreSQL can not store a null character"));
    // They can still be looked for.
    let count = |filter| ash::count(titled("Large").filter(filter), ()).unwrap();
    create(map! { title: "Large 1", score: i64::MAX }).unwrap();
    assert_eq!(count(expr!(score < ^(1i128 << 64))), 1);
    assert_eq!(count(expr!(score == ^(1i128 << 64) or title == "a\0b")), 0);
    assert_eq!(count(expr!(score + 1 == ^(1i128 << 63))), 1);
}

#[test]
fn constraints_are_errors_of_their_fields() {
    needs_database!();
    create_tables();
    let first = post("Taken");
    let error = ash::create_input(Post, map! { title: "Taken" }, ()).unwrap_err();
    assert!(error.to_string().contains("title: is used already"), "{error}");
    assert_eq!(error.class(), ErrorClass::Invalid);
    let id = first["id"].clone();
    let changeset = Changeset::for_create(Post, "create", map! { title: "Other" }, ())
        .force_change_attribute("id", id);
    assert_error(ash::create(changeset, ()), "id: has already been taken");
    let other = post("Taken too");
    assert_error(ash::update_input(&other, map! { title: "Taken" }, ()), "title: is used already");
    let bulk = ash::bulk_create(
        [map! { title: "Bulk taken" }, map! { title: "Bulk taken" }],
        Post,
        "create",
        opts! { return_errors: true },
    );
    assert_eq!(ash::count(titled("Bulk taken"), ()).unwrap(), 0);
    assert!(bulk.errors.unwrap()[0].to_string().contains("title: is used already"));

    client()
        .batch_execute(
            "ALTER TABLE actions_comments ADD CONSTRAINT actions_comments_post_id_fkey
             FOREIGN KEY (post_id) REFERENCES actions_posts (id)",
        )
        .unwrap();
    let input = map! { post_id: "6b2f5a0e-93c3-4a6f-8a52-000000000001", likes: -1 };
    assert_error(ash::create_input(Comment, input, ()), "post_id: does not exist");
    let input = map! { post_id: first["id"].clone(), likes: -1 };
    ash::create_input(Comment, input, ()).unwrap();
    assert_error(ash::destroy(&first, ()), "would leave records behind");
    client()
        .batch_execute("ALTER TABLE actions_comments DROP CONSTRAINT actions_comments_post_id_fkey")
        .unwrap();
}

#[test]
fn atomic_updates_respect_constraints() {
    needs_database!();
    create_tables();
    let post = post("Atomic");
    assert_eq!(
        ash::update(Changeset::for_update(&post, "score", (), ()), ()).unwrap()["score"],
        1.into()
    );
    let subtract =
        Changeset::for_update(&post, "update", (), ()).atomic_update("score", expr!(score - 5));
    assert_error(ash::update(subtract, ()), "must be greater than or equal to 0");
    assert_eq!(ash::read(titled("Atomic"), ()).unwrap().into_records()[0]["score"], 1.into());
    let clear =
        Changeset::for_update(&post, "update", (), ()).atomic_update("title", expr!(secret));
    assert_error(ash::update(clear, ()), "attribute title is required");
}

#[test]
fn many_records_at_once() {
    needs_database!();
    create_tables();
    // More values than a statement can have parameters.
    let count = 12_000;
    let inputs = (0..count).map(|index| map! { title: format!("Many {index}"), score: index });
    let options = opts! { batch_size: count, return_records: true, return_errors: true };
    let created = ash::bulk_create(inputs, Post, "create", options);
    assert_eq!(created.error_count, 0, "{:?}", created.errors);
    let records = created.records.unwrap();
    assert!(
        records.iter().enumerate().all(|(index, record)| record["score"] == Value::from(index))
    );

    let some = || titled("Many").filter(expr!(score >= 11_000));
    let options = opts! { return_records: true, return_errors: true, strategy: &[ash::resource::BulkStrategy::Atomic] };
    let updated = ash::bulk_update(some(), "update", map! { secret: "x" }, options.clone());
    assert_eq!(updated.records.unwrap().len(), 1000);
    let destroyed = ash::bulk_destroy(some().sort("score").limit(10), "destroy", (), options);
    assert_eq!(destroyed.records.unwrap().len(), 10);
    assert_eq!(ash::count(titled("Many"), ()).unwrap(), count - 10);
}

#[test]
fn aggregates_of_queries() {
    needs_database!();
    create_tables();
    for (index, score) in [3, 1, 2].into_iter().enumerate() {
        let title = format!("Aggregate {index}");
        ash::create_input(Post, map! { title: title, score: score }, ()).unwrap();
    }
    let query = || titled("Aggregate");
    assert_eq!(ash::count(query(), ()).unwrap(), 3);
    assert_eq!(ash::sum(query(), "score", ()).unwrap(), 6.into());
    assert_eq!(ash::sum(query().sort("-score").limit(2), "score", ()).unwrap(), 5.into());
    assert_eq!(ash::avg(query(), "score", ()).unwrap(), 2.0.into());
    assert_eq!(ash::max(query(), "score", ()).unwrap(), 3.into());
    assert_eq!(ash::first(query().sort("score"), "title", ()).unwrap(), "Aggregate 1".into());
    assert_eq!(ash::list(query().sort("score"), "score", ()).unwrap(), [1, 2, 3].map(Value::from));
    assert!(ash::exists(query().filter(expr!(score > 2)), ()).unwrap());
    // Calculations are aggregated in memory.
    assert_eq!(ash::max(query(), "shout", ()).unwrap(), "aggregate 2!".into());
}

// ---------------------------------------------------------------------------------- Other shapes

resource! {
    pub Counter, domain: Blog, data_layer: Postgres;
    postgres { table "actions_counters" }
    attributes {
        integer_primary_key :id
        attribute :name, :ci_string, public?: true, allow_nil?: false
        attribute :value, :integer, public?: true, default: 1
        attribute :archived, :boolean, public?: true, default: false
    }
    identities { identity :unique_name, [:name] }
    actions { defaults [:read, :destroy, create: :*, update: :*] }
}
resource! {
    pub Membership, domain: Blog, data_layer: Postgres;
    postgres { table "actions_memberships" }
    attributes {
        attribute :user, :string, primary_key?: true, allow_nil?: false, public?: true
        attribute :group, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :role, :string, public?: true
    }
    actions { defaults [:read, :destroy, create: :*, update: :*] }
}

#[test]
fn keys_that_the_database_generates() {
    needs_database!();
    create_table(Counter);
    let create = |name: &str| ash::create_input(Counter, map! { name: name }, ()).unwrap();
    let (first, second) = (create("a"), create("B"));
    assert_eq!((&first["id"], &second["id"]), (&1.into(), &2.into()));
    assert_error(
        ash::create_input(Counter, map! { name: "b" }, ()),
        "name: has already been taken",
    );
    let bulk = [map! { name: "c" }, map! { name: "d" }];
    let bulk = ash::bulk_create(bulk, Counter, "create", opts! { return_records: true });
    assert_eq!(bulk.records.unwrap().len(), 2);
    let names = ash::read(Query::new(Counter).sort("name"), ()).unwrap().into_records();
    let names: Vec<String> = names.iter().map(|r| r["name"].to_string()).collect();
    assert_eq!(names, ["a", "B", "c", "d"]);
}

#[test]
fn keys_of_several_attributes() {
    needs_database!();
    create_table(Membership);
    let create = |user: &str, group: i32, role: &str| {
        ash::create_input(Membership, map! { user: user, group: group, role: role }, ())
    };
    let ada = create("ada", 1, "admin").unwrap();
    create("ada", 2, "guest").unwrap();
    assert_error(create("ada", 1, "guest"), "has already been taken");
    ash::update_input(&ada, map! { role: "owner" }, ()).unwrap();
    let key = map! { user: "ada", group: 2 };
    assert_eq!(ash::get(Membership, key, ()).unwrap()["role"], "guest".into());
    // Changing the key moves the record.
    let moved = ash::update_input(&ada, map! { group: 3 }, ()).unwrap();
    assert_eq!(values(Membership, "group"), [2.into(), 3.into()]);
    ash::destroy(&moved, ()).unwrap();
    let limited = Query::new(Membership).sort("group").limit(1);
    let options = opts! { return_records: true, return_errors: true };
    let updated = ash::bulk_update(limited, "update", map! { role: "x" }, options);
    assert_eq!(updated.records.unwrap()[0]["role"], "x".into());
}

#[test]
fn upserts() {
    needs_database!();
    resource! {
        pub Upserted, domain: Blog, data_layer: Postgres;
        postgres { table "actions_upserts" }
        attributes {
            uuid_primary_key :id, writable?: true
            attribute :name, :ci_string, public?: true
            attribute :count, :integer, public?: true, default: 1
            attribute :archived, :boolean, public?: true, default: false
        }
        identities { identity :active_name, [:name] { where expr(archived == false) } }
        actions { defaults [:read, create: :*, update: :*] }
    }
    create_table(Upserted);
    let upsert = |input: Map, change: &dyn Fn(Changeset) -> Changeset| {
        let mut opts = Opts::new().upsert(true).upsert_identity("active_name");
        opts.upsert_fields = Some(UpsertFields::Fields(vec![]));
        ash::create(change(Changeset::for_create(Upserted, "create", input, opts)), ())
    };
    let count = |changeset: Changeset| changeset.atomic_update("count", expr!(count + 1));
    let action = |record: &Record| record.get_metadata("upsert_action").cloned().unwrap();

    let first = upsert(map! { name: "Ada" }, &count).unwrap();
    assert_eq!((&first["count"], action(&first)), (&1.into(), Value::atom("create")));
    let second = upsert(map! { name: "ADA" }, &count).unwrap();
    assert_eq!((&second["count"], action(&second)), (&2.into(), Value::atom("update")));
    assert_eq!((&second["id"], second["name"].to_string()), (&first["id"], "Ada".into()));
    // In the transaction that created the record as well.
    transact(Upserted, || {
        let created = upsert(map! { name: "Tx" }, &count)?;
        let updated = upsert(map! { name: "tx" }, &count)?;
        assert_eq!(
            (action(&created), action(&updated)),
            (Value::atom("create"), Value::atom("update"))
        );
        Ok(())
    })
    .unwrap();

    // The condition refers to the stored and to the new values.
    let greater = |changeset: Changeset| {
        changeset.filter(expr!(count < upsert_conflict(:count))).force_change_attribute("count", 10)
    };
    let mut replacing = Opts::new().upsert(true).upsert_identity("active_name");
    replacing.upsert_fields = Some(UpsertFields::Replace(vec![atom!("count")]));
    let input = map! { name: "ada" };
    let changeset = || Changeset::for_create(Upserted, "create", input.clone(), replacing.clone());
    assert_eq!(ash::create(greater(changeset()), ()).unwrap()["count"], 10.into());
    let error = ash::create(greater(changeset()), ()).unwrap_err();
    assert!(error.has_kind(ErrorKind::StaleRecord), "{error}");
    let options = opts! { return_skipped_upsert: true };
    let skipped = ash::create(greater(changeset()), options).unwrap();
    assert_eq!(skipped.get_metadata("upsert_skipped"), Some(&true.into()));

    // The identity is not about archived records.
    ash::update_input(&first, map! { archived: true }, ()).unwrap();
    let third = upsert(map! { name: "ada" }, &count).unwrap();
    assert_ne!(third["id"], first["id"]);
    // `nil` is not the name of anybody.
    for _ in 0..2 {
        assert_eq!(action(&upsert(map! {}, &count).unwrap()), Value::atom("create"));
    }
    // What has no translation is evaluated in memory, with the record locked.
    let split = |changeset: Changeset| {
        changeset.atomic_update("count", expr!(string_position("abc" <> name, "a") + count + 5))
    };
    assert_eq!(upsert(map! { name: "ADA" }, &split).unwrap()["count"], 6.into());
    assert_eq!(action(&upsert(map! { name: "New" }, &split).unwrap()), Value::atom("create"));
    // A new record that the identity is not about does not conflict with the ones that it is about.
    for change in [&count as &dyn Fn(Changeset) -> Changeset, &split] {
        let created = upsert(map! { name: "ada", archived: true }, change).unwrap();
        assert_eq!(action(&created), Value::atom("create"));
    }
    let conflict = map! { id: third["id"].clone(), name: "Else" };
    assert_error(upsert(conflict.clone(), &split), "id: has already been taken");
    assert_error(upsert(conflict, &count), "id: has already been taken");
}

#[test]
fn records_outside_of_the_base_filter() {
    needs_database!();
    resource! {
        pub Archived, domain: Blog, data_layer: Postgres;
        resource { base_filter expr(is_nil(archived_at)) }
        postgres { table "actions_archived" }
        attributes {
            uuid_primary_key :id, writable?: true
            attribute :name, :string, public?: true
            attribute :archived_at, :utc_datetime
        }
        identities { identity :unique_name, [:name] }
        actions {
            defaults [:read, create: :*, update: :*]
            destroy :archive { primary? true  soft? true  change set_attribute(:archived_at, Value::now) }
        }
    }
    create_table(Archived);
    let create = |opts: Opts| {
        let id = "6b2f5a0e-93c3-4a6f-8a52-000000000001";
        ash::create_input(Archived, map! { id: id, name: "a" }, opts)
    };
    let record = create(Opts::new()).unwrap();
    ash::destroy(&record, ()).unwrap();
    assert!(values(Archived, "id").is_empty());
    // The name is free again, but the primary key is not.
    ash::create_input(Archived, map! { name: "a" }, ()).unwrap();
    assert_error(create(Opts::new()), "id: has already been taken");
    // An upsert neither updates nor returns the hidden record.
    assert_error(create(Opts::new().upsert(true)), "has already been taken");
    let mut client = client();
    let row =
        client.query_one("SELECT count(*) FROM actions_archived WHERE archived_at IS NULL", &[]);
    assert_eq!(row.unwrap().get::<_, i64>(0), 1);
}

#[test]
fn tenants_by_attribute() {
    needs_database!();
    resource! {
        pub Tenanted, domain: Blog, data_layer: Postgres;
        postgres { table "actions_tenants" }
        multitenancy { strategy :attribute  attribute :org }
        attributes {
            uuid_primary_key :id
            attribute :org, :integer, public?: true
            attribute :name, :string, public?: true
        }
        identities { identity :unique_name, [:name] }
        actions { defaults [:read, :destroy, create: :*, update: :*] }
    }
    create_table(Tenanted);
    let of = |org: i32| opts! { tenant: org };
    let first = ash::create_input(Tenanted, map! { name: "a" }, of(1)).unwrap();
    ash::create_input(Tenanted, map! { name: "a" }, of(2)).unwrap();
    let again = ash::create_input(Tenanted, map! { name: "a" }, of(1));
    assert_error(again, "name: has already been taken");
    let upserted = of(2).upsert(true).upsert_identity("unique_name");
    assert_ne!(
        ash::create_input(Tenanted, map! { name: "a" }, upserted).unwrap()["id"],
        first["id"]
    );
    for org in [1, 2] {
        let records = ash::read(Tenanted, of(org)).unwrap().into_records();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0]["org"], org.into());
    }
    let all = ash::bulk_update(Tenanted, "update", map! { name: "b" }, of(1).return_records(true));
    assert_eq!(all.records.unwrap().len(), 1);
}

#[test]
fn what_is_not_supported_is_refused() {
    needs_database!();
    create_tables();
    let resource = Post::resource();
    assert!(!data_layer::can(resource, Feature::Distinct));
    assert!(!data_layer::can(resource, Feature::Temporal));
    assert_error(ash::read(titled("x").distinct("title"), ()), "does not support distincting");
    let sql = expr!(fragment("lower(?)", title) == "x");
    assert_error(ash::read(titled("x").filter(sql), ()), "does not support the function");
    for filter in [
        expr!(string_position(title, "a") == 1),
        expr!(string_length(title, :graphemes) == 1),
        expr!(not(string_split(title, ",") == ["a"])),
        expr!(title == "a" and string_position(title, "a") == 1),
        expr!(title == "a" or string_position(title, "a") == 1),
    ] {
        let error = ash::read(titled("x").filter(filter), ()).unwrap_err();
        assert!(error.to_string().contains("can not translate"), "{error}");
        assert_eq!(error.class(), ErrorClass::Framework);
    }
}

// ---------------------------------------------------------------------------------- Hooks and joins

/// Remembers the records that were written in one statement.
struct Remember;
static REMEMBERED: std::sync::Mutex<Vec<Value>> = std::sync::Mutex::new(vec![]);
#[callbacks]
impl Change for Remember {
    fn atomic(&self, _: &Changeset, _: &Context) -> Result<Atomic<AtomicChange>> {
        Ok(Atomic::Atomic(AtomicChange::default()))
    }
    fn after_batch(
        &self,
        written: Vec<(Changeset, Record)>,
        _: &Context,
    ) -> Vec<BatchItem<Record>> {
        REMEMBERED.lock().unwrap().extend(written.iter().map(|(_, tag)| tag.value("name")));
        written.into_iter().map(|(_, tag)| BatchItem::Ok(tag)).collect()
    }
}
resource! {
    pub Tag, domain: Blog, data_layer: Postgres;
    postgres { table "actions_tags" }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :size, :integer, public?: true
    }
    relationships {
        many_to_many :bundles, Bundle {
            through BundleTag
            source_attribute_on_join_resource :tag_id
            destination_attribute_on_join_resource :bundle_id
        }
    }
    actions {
        defaults [:read, create: :*]
        update :grow {
            accept []
            change atomic_update(:size, expr(size + 1))
            change Remember { where [attribute_equals(:name, "b")] }
        }
    }
}
resource! {
    pub Bundle, domain: Blog, data_layer: Postgres;
    postgres { table "actions_bundles" }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    actions { defaults [:read, create: :*] }
}
resource! {
    pub BundleTag, domain: Blog, data_layer: Postgres;
    postgres { table "actions_bundle_tags" }
    relationships {
        belongs_to :tag, Tag, primary_key?: true, allow_nil?: false, attribute_public?: true
        belongs_to :bundle, Bundle, primary_key?: true, allow_nil?: false, attribute_public?: true
    }
    actions { defaults [:read, create: :*] }
}

#[test]
fn hooks_with_conditions_and_relationships_through_others() {
    needs_database!();
    create_table(Tag);
    create_table(Bundle);
    create_table(BundleTag);
    let tag = |name: &str| ash::create_input(Tag, map! { name: name, size: 1 }, ()).unwrap();
    let (first, second) = (tag("a"), tag("b"));
    let options = opts! { return_records: true, return_errors: true };
    let grown = ash::bulk_update(Tag, "grow", (), options);
    assert_eq!(grown.records.map(|records| records.len()), Some(2), "{:?}", grown.errors);
    // The condition of the change is only true for one of them.
    assert_eq!(*REMEMBERED.lock().unwrap(), ["b".into()]);

    let bundle = ash::create_input(Bundle, map! { name: "x" }, ()).unwrap();
    for tag in [&first, &second] {
        let input = map! { tag_id: tag["id"].clone(), bundle_id: bundle["id"].clone() };
        ash::create_input(BundleTag, input, ()).unwrap();
    }
    let loaded = ash::load(vec![first, second], ["bundles"], ()).unwrap();
    assert!(loaded.iter().all(|tag| tag.related_list("bundles")[0]["name"] == "x".into()));
    let query = Query::new(Tag).filter(expr!(name == "a" and exists(bundles, name == "x")));
    assert_eq!(ash::read(query, ()).unwrap().into_records().len(), 1);
}

// ---------------------------------------------------------------------------------- Bulk writes

/// A table that only one test uses, and maybe a pool of its own.
macro_rules! jobs {
    ($name:ident, $table:literal $(, :$repo:ident)?) => {
        resource! {
            pub $name, domain: Blog, data_layer: Postgres;
            postgres { table $table  $(repo :$repo)? }
            attributes {
                integer_primary_key :id
                attribute :name, :string, public?: true
                attribute :kind, :atom, public?: true, constraints: [one_of: [:a, :b]], default: :a
                attribute :count, :integer, public?: true, default: 0
            }
            identities { identity :unique_name, [:name] }
            actions { defaults [:read, :destroy, create: :*, update: :*] }
        }
    };
}
fn sql(text: &str) {
    client().batch_execute(text).unwrap();
}
fn count(text: &str) -> i64 {
    client().query_one(text, &[]).unwrap().get(0)
}
fn all_at_once() -> Opts {
    opts! { strategy: &[BulkStrategy::Atomic], return_records: true, return_errors: true }
}
/// An expression without a translation, so that it is evaluated in memory.
fn next_count(in_memory: bool) -> Expr {
    if in_memory { expr!(count + string_position(name, name) + 1) } else { expr!(count + 1) }
}

#[test]
fn a_limit_holds_for_every_plan() {
    needs_database!();
    jobs!(Planned, "actions_planned", :bad_plans);
    // With these settings, and without knowing how many rows there are, PostgreSQL runs a subquery
    // in a condition again for every row.
    const SETTINGS: [&str; 3] = ["enable_hashjoin", "enable_mergejoin", "enable_material"];
    let settings = SETTINGS.map(|name| format!("-c {name}=off")).join(" ");
    start_repo("bad_plans", &settings, 1, Duration::from_secs(20));
    create_table(Planned);
    sql("ALTER TABLE actions_planned SET (autovacuum_enabled = off)");
    let fill = || {
        sql("TRUNCATE actions_planned; INSERT INTO actions_planned (name, count) VALUES ('0', 0);
             ANALYZE actions_planned; INSERT INTO actions_planned (name, count)
             SELECT i::text, 0 FROM generate_series(1, 40) AS i");
    };
    fill();
    let mut client = client();
    let mut transaction = client.transaction().unwrap();
    for name in SETTINGS {
        transaction.batch_execute(&format!("SET LOCAL {name} = off")).unwrap();
    }
    let deleted = "DELETE FROM actions_planned WHERE id IN (
                   SELECT id FROM actions_planned WHERE count = 0 ORDER BY id LIMIT 1 FOR UPDATE)";
    let deleted = transaction.execute(deleted, &[]).unwrap();
    assert!(deleted > 1, "this does not give the plan any more that the test is about");
    transaction.rollback().unwrap();

    let query = || Query::new(Planned).filter(expr!(count == 0));
    for (query, expected) in [
        (query().sort("id").limit(1), 1),
        (query().limit(3), 3),
        (query().sort("-id").offset(39), 2),
        (query().sort("name").limit(2).offset(1), 2),
        (query().sort("id").limit(2).lock(LockType::from("FOR UPDATE SKIP LOCKED")), 2),
        (query().lock(LockType::from("FOR UPDATE SKIP LOCKED")), 41),
    ] {
        for returns in [true, false] {
            let options = || all_at_once().return_records(returns);
            fill();
            let updated = ash::bulk_update(query.clone(), "update", map! { count: 1 }, options());
            assert_eq!(updated.error_count, 0, "{:?}", updated.errors);
            assert_eq!(count("SELECT count(*) FROM actions_planned WHERE count = 1"), expected);
            fill();
            let destroyed = ash::bulk_destroy(query.clone(), "destroy", (), options());
            assert_eq!(destroyed.error_count, 0, "{:?}", destroyed.errors);
            assert_eq!(count("SELECT count(*) FROM actions_planned"), 41 - expected);
            for written in [updated.records, destroyed.records] {
                let returned = written.unwrap_or_default().len() as i64;
                assert_eq!(returned, if returns { expected } else { 0 });
            }
        }
    }
}

#[test]
fn the_lock_of_a_query_says_how_a_bulk_write_waits() {
    needs_database!();
    jobs!(Queued, "actions_queued", :queued);
    // Nothing waits forever for the lock of this test.
    start_repo("queued", "-c lock_timeout=2s", 1, Duration::from_secs(20));
    create_table(Queued);
    sql("INSERT INTO actions_queued (name, count) VALUES ('locked', 0), ('free', 0)");
    let mut other = client();
    let mut transaction = other.transaction().unwrap();
    transaction
        .batch_execute("SELECT * FROM actions_queued WHERE name = 'locked' FOR UPDATE")
        .unwrap();
    for lock in ["FOR UPDATE", "FOR NO KEY UPDATE", "FOR SHARE", "FOR KEY SHARE"] {
        for limit in [None, Some(1)] {
            for in_memory in [false, true] {
                let update = |waits: &str| {
                    let lock = LockType::Custom(format!("{lock} {waits}"));
                    let query = Query::new(Queued).sort("id").limit(limit).lock(lock);
                    let mut options = all_at_once();
                    options.atomic_update = Some(vec![(atom!("count"), next_count(in_memory))]);
                    ash::bulk_update(query, "update", (), options)
                };
                let updated = update("SKIP LOCKED");
                assert_eq!(updated.error_count, 0, "{lock} {limit:?} {:?}", updated.errors);
                assert_eq!(updated.records.unwrap()[0]["name"], "free".into());
                let errors = update("NOWAIT").errors.unwrap();
                assert!(errors[0].to_string().contains("could not obtain lock"), "{errors:?}");
            }
        }
    }
    let free = Query::new(Queued).lock(LockType::from("FOR SHARE SKIP LOCKED"));
    let destroyed = ash::bulk_destroy(free, "destroy", (), all_at_once());
    assert_eq!(destroyed.records.unwrap()[0]["count"], 16.into());
    transaction.rollback().unwrap();
    assert_eq!(values(Queued, "name"), ["locked".into()]);
}

#[test]
fn a_write_whose_result_can_not_be_read_leaves_nothing_behind() {
    needs_database!();
    jobs!(Unreadable, "actions_unreadable");
    create_table(Unreadable);
    let record = ash::create_input(Unreadable, map! { name: "x" }, ()).unwrap();
    // Something else has written a value that the attribute does not allow.
    sql("INSERT INTO actions_unreadable (name, kind, count) VALUES ('y', 'a', 0);
         UPDATE actions_unreadable SET kind = 'gone' WHERE name = 'x';
         CREATE FUNCTION actions_unreadable() RETURNS trigger LANGUAGE plpgsql AS
         $$ BEGIN NEW.kind := 'gone'; RETURN NEW; END $$;
         CREATE TRIGGER t BEFORE INSERT ON actions_unreadable
         FOR EACH ROW WHEN (NEW.name = 'z') EXECUTE FUNCTION actions_unreadable()");
    let unchanged = || {
        let stored =
            "SELECT count(*) FROM actions_unreadable WHERE count = 0 AND name IN ('x', 'y')";
        assert_eq!((count(stored), count("SELECT count(*) FROM actions_unreadable")), (2, 2));
    };
    let is_error = |result: BulkResult| {
        assert!(result.errors.unwrap()[0].has_kind(ErrorKind::InvalidStoredData));
        unchanged();
    };
    is_error(ash::bulk_update(Unreadable, "update", map! { count: 1 }, all_at_once()));
    is_error(ash::bulk_update(
        Query::new(Unreadable).limit(5),
        "update",
        map! { count: 1 },
        all_at_once(),
    ));
    is_error(ash::bulk_destroy(Unreadable, "destroy", (), all_at_once()));
    is_error(ash::bulk_create([map! { name: "z" }], Unreadable, "create", all_at_once()));
    let upsert = Opts::new().upsert(true).upsert_identity("unique_name");
    for result in [
        ash::update_input(&record, map! { count: 1 }, ()),
        ash::create_input(Unreadable, map! { name: "z" }, ()),
        ash::create_input(Unreadable, map! { name: "x", count: 1 }, upsert),
    ] {
        assert!(result.unwrap_err().has_kind(ErrorKind::InvalidStoredData));
        unchanged();
    }
    // Also when nobody cares about the error, in a transaction or a savepoint of it.
    let changeset = Changeset::for_update(&record, "update", map! { count: 1 }, ());
    let mut write = || {
        assert!(data_layer::update(Unreadable::resource(), &changeset).is_err());
        TransactionOutcome::Commit
    };
    let run = |body: &mut dyn FnMut() -> TransactionOutcome| {
        Postgres.transaction(Unreadable::resource(), body, None, &TransactionReason::custom())
    };
    assert!(run(&mut write).unwrap_err().has_kind(ErrorKind::InvalidStoredData));
    unchanged();
    run(&mut || {
        assert!(run(&mut write).unwrap_err().has_kind(ErrorKind::InvalidStoredData));
        TransactionOutcome::Commit
    })
    .unwrap();
    unchanged();
}

#[test]
fn records_that_a_trigger_skips_are_an_error() {
    needs_database!();
    jobs!(Skipped, "actions_skipped");
    create_table(Skipped);
    sql("CREATE FUNCTION actions_skipped() RETURNS trigger LANGUAGE plpgsql AS
         $$ BEGIN RETURN NULL; END $$;
         CREATE TRIGGER t BEFORE INSERT ON actions_skipped
         FOR EACH ROW WHEN (NEW.name = 'b') EXECUTE FUNCTION actions_skipped()");
    for returns in [true, false] {
        let inputs = ["a", "b", "c"].map(|name| map! { name: name });
        let options = all_at_once().return_records(returns);
        let created = ash::bulk_create(inputs, Skipped, "create", options);
        let errors = created.errors.unwrap();
        assert!(errors[0].to_string().contains("only created 2 of 3 records"), "{errors:?}");
        assert!(values(Skipped, "name").is_empty());
    }
    assert_error(ash::create_input(Skipped, map! { name: "b" }, ()), "only created 0 of 1");
}

// ---------------------------------------------------------------------------------- Special tables

#[test]
fn partitioned_tables() {
    needs_database!();
    resource! {
        pub Measured, domain: Blog, data_layer: Postgres;
        postgres { table "actions_measured" }
        attributes {
            attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
            attribute :region, :string, primary_key?: true, allow_nil?: false, public?: true
            attribute :value, :integer, public?: true
            attribute :parent_id, :integer, public?: true
        }
        relationships {
            belongs_to :parent, Measured, define_attribute?: false, source_attribute: :parent_id
        }
        identities { identity :unique_value, [:value, :region] }
        actions { defaults [:read, :destroy, create: :*, update: :*] }
    }
    sql("CREATE TABLE actions_measured (id bigint, region text, value bigint NOT NULL,
             parent_id bigint, CONSTRAINT actions_measured_pkey PRIMARY KEY (id, region))
             PARTITION BY LIST (region);
         CREATE UNIQUE INDEX actions_measured_unique_value_index ON actions_measured (value, region);
         CREATE TABLE actions_measured_a PARTITION OF actions_measured FOR VALUES IN ('a');
         -- This one has its columns in another order.
         CREATE TABLE actions_measured_b (value bigint NOT NULL, region text NOT NULL,
             parent_id bigint, id bigint NOT NULL);
         ALTER TABLE actions_measured ATTACH PARTITION actions_measured_b FOR VALUES IN ('b');
         CREATE TABLE actions_parents (id bigint PRIMARY KEY);
         ALTER TABLE actions_measured ADD FOREIGN KEY (parent_id) REFERENCES actions_parents;
         ALTER TABLE actions_measured ADD CHECK (value > 0)");
    let create = |id: i32, region: &str, value: Value| {
        ash::create_input(Measured, map! { id: id, region: region, value: value }, ())
    };
    for region in ["a", "b"] {
        for (value, action) in [(1, "create"), (2, "update"), (3, "update")] {
            let mut options = Opts::new().upsert(true);
            options.upsert_fields = Some(UpsertFields::Replace(vec![atom!("value")]));
            let input = map! { id: 1, region: region, value: value };
            let record = ash::create_input(Measured, input, options).unwrap();
            assert_eq!(record["value"], value.into());
            assert_eq!(record.get_metadata("upsert_action"), Some(&Value::atom(action)));
        }
        // The names in these errors are those of the partition.
        assert_error(create(1, region, 9.into()), "id, region: has already been taken");
        assert_error(create(2, region, 3.into()), "value, region: has already been taken");
        assert_error(create(2, region, Value::Nil), "attribute value is required");
        assert_error(create(2, region, (-1).into()), "value: is invalid");
        let orphan = map! { id: 2, region: region, value: 5, parent_id: 7 };
        assert_error(ash::create_input(Measured, orphan, ()), "parent_id: does not exist");
    }
    let limited = Query::new(Measured).filter(expr!(value == 3)).limit(1);
    let updated = ash::bulk_update(limited, "update", map! { value: 4 }, all_at_once());
    assert_eq!(updated.records.unwrap().len(), 1);
    assert_eq!(values(Measured, "value"), [3.into(), 4.into()]);
}

#[test]
fn keys_that_only_the_database_may_write() {
    needs_database!();
    jobs!(Always, "actions_always");
    create_table(Always);
    sql("ALTER TABLE actions_always ALTER COLUMN id SET GENERATED ALWAYS");
    let first = ash::create_input(Always, map! { name: "a" }, ()).unwrap();
    let upsert = |fields: Vec<Atom>| {
        let mut options = Opts::new().upsert(true).upsert_identity("unique_name");
        options.upsert_fields = Some(UpsertFields::Fields(fields));
        ash::create_input(Always, map! { name: "a", count: 5 }, options).unwrap()
    };
    let same = upsert(vec![]);
    assert_eq!((&same["id"], &same["count"]), (&first["id"], &0.into()));
    assert_eq!(upsert(vec![atom!("count")])["count"], 5.into());
    // An update without changes also reads the record.
    let changeset = Changeset::for_update(&first, "update", (), ());
    let read = data_layer::update(Always::resource(), &changeset).unwrap();
    assert_eq!(read["count"], 5.into());
    let read = ash::bulk_update(Always, "update", (), all_at_once());
    assert_eq!(read.records.unwrap()[0]["count"], 5.into());
}

#[test]
fn an_upsert_keeps_the_key_that_the_database_has_generated() {
    needs_database!();
    jobs!(Generated, "actions_generated");
    create_table(Generated);
    let first =
        ash::create_input(Generated, map! { name: "a", kind: Value::atom("b") }, ()).unwrap();
    for (count, in_memory) in [(1, false), (2, true)] {
        let mut options = Opts::new().upsert(true).upsert_identity("unique_name");
        options.upsert_fields = Some(UpsertFields::ReplaceAll);
        let condition =
            if in_memory { expr!(string_position(name, name) == 0) } else { expr!(true) };
        options.upsert_condition = Some(condition);
        let input = map! { name: "a", count: count };
        let updated = ash::create_input(Generated, input, options.clone()).unwrap();
        assert_eq!((&updated["id"], &updated["count"]), (&first["id"], &count.into()));
        // Everything else is replaced.
        assert_eq!(updated["kind"], Value::atom("a"));
        let options = options.return_records(true).return_errors(true);
        let input = map! { name: "a", count: count + 10 };
        let updated = ash::bulk_create([input], Generated, "create", options);
        let updated = updated.records.unwrap().remove(0);
        assert_eq!((&updated["id"], &updated["count"]), (&first["id"], &(count + 10).into()));
    }
}

#[test]
fn tenants_with_schemas_of_their_own_are_refused() {
    needs_database!();
    resource! {
        pub Shared, domain: Blog, data_layer: Postgres;
        postgres { table "actions_shared" }
        multitenancy { strategy :context  global? true }
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true
        }
        identities { identity :unique_name, [:name] }
        actions { defaults [:read, :destroy, create: :*, update: :*] }
    }
    create_table(Shared);
    sql("INSERT INTO actions_shared VALUES (gen_random_uuid(), 'a')");
    let record = ash::read(Shared, ()).unwrap().into_records().remove(0);
    let refused = |error: &AshError| {
        assert!(error.to_string().contains("does not support multitenancy"), "{error}");
        assert_eq!(count("SELECT count(*) FROM actions_shared WHERE name = 'a'"), 1);
        assert_eq!(count("SELECT count(*) FROM actions_shared"), 1);
    };
    for tenant in [Value::Nil, "t1".into()] {
        let of = |options: Opts| options.tenant(tenant.clone());
        let upsert = || {
            let mut options = Opts::new().upsert(true).upsert_identity("unique_name");
            options.upsert_fields = Some(UpsertFields::ReplaceAll);
            options
        };
        let input = || map! { name: "b" };
        for options in [Opts::new(), upsert()] {
            let created = ash::create_input(Shared, input(), of(options.clone()));
            refused(&created.unwrap_err());
            let options = of(options.return_errors(true));
            let created = ash::bulk_create([input()], Shared, "create", options);
            refused(&created.errors.unwrap()[0]);
        }
        let changeset = Changeset::for_update(&record, "update", input(), of(Opts::new()));
        refused(&ash::update(changeset, ()).unwrap_err());
        refused(&ash::destroy(&record, of(Opts::new())).unwrap_err());
        for strategy in [BulkStrategy::Atomic, BulkStrategy::AtomicBatches, BulkStrategy::Stream] {
            let options = || of(opts! { strategy: &[strategy], return_errors: true });
            let updated = ash::bulk_update(Shared, "update", input(), options());
            refused(&updated.errors.unwrap()[0]);
            let destroyed = ash::bulk_destroy(Shared, "destroy", (), options());
            refused(&destroyed.errors.unwrap()[0]);
        }
    }
}

// ---------------------------------------------------------------------------------- Constraints

resource! {
    pub Member, domain: Blog, data_layer: Postgres;
    postgres {
        table "actions_members"
        constraints [
            has_an_adult_age: [fields: [:age], message: "must be an adult"],
            one_per_room: [fields: [:room, :name]],
            unnamed_team: [fields: :team_id, message: "is not a team"],
        ]
    }
    attributes {
        integer_primary_key :id, writable?: true, public?: true
        attribute :name, :string, public?: true
        attribute :age, :integer, public?: true
        attribute :room, :integer, public?: true
        attribute :rank, :integer, public?: true
        attribute :boss_id, :integer, public?: true
        attribute :team_id, :integer, public?: true
        attribute :organization_or_department_id, :integer, public?: true
    }
    relationships {
        belongs_to :boss, Member, define_attribute?: false
        belongs_to :team, Member, define_attribute?: false
        belongs_to :organization_or_department, Member, define_attribute?: false
    }
    actions { defaults [:read, :destroy, create: :*, update: :*] }
}
resource! {
    pub Badge, domain: Blog, data_layer: Postgres;
    postgres { table "actions_badges" }
    attributes {
        uuid_primary_key :id, writable?: true, public?: true
        attribute :member_id, :integer, public?: true
    }
    relationships { belongs_to :member, Member, define_attribute?: false }
    actions { defaults [:read, :destroy, create: :*, update: :*] }
}

#[test]
fn violations_are_errors_of_what_they_are_about() {
    needs_database!();
    create_table(Member);
    create_table(Badge);
    let member = |input: Map| ash::create_input(Member, input, ());
    let fails = |result: Result<Record>, text: &str| {
        let error = assert_error(result, text);
        assert_eq!(error.class(), ErrorClass::Invalid, "{error}");
        // The original error has the details.
        assert!(error.find_source::<postgres::Error>().is_some());
        error
    };

    // Constraints with a name that PostgreSQL gives them, that the resource knows, or that nobody does.
    sql("ALTER TABLE actions_members
             ADD CHECK (rank > 0),
             ADD CONSTRAINT has_an_adult_age CHECK (age >= 18),
             ADD CONSTRAINT not_too_much CHECK (rank < 100),
             ADD CONSTRAINT one_per_room EXCLUDE (room WITH =),
             ADD CONSTRAINT unnamed_team FOREIGN KEY (team_id) REFERENCES actions_members");
    fails(member(map! { rank: 0 }), "rank: is invalid");
    fails(member(map! { age: 17 }), "age: must be an adult");
    fails(member(map! { rank: 100 }), "violates the constraint `not_too_much`");
    fails(member(map! { team_id: 1000 }), "team_id: is not a team");
    member(map! { room: 1 }).unwrap();
    let error = fails(member(map! { room: 1 }), "conflicts with another record");
    assert_eq!(error.errors()[0].get("fields"), Some(&list![atom!("room"), atom!("name")]));

    // Records that others refer to.
    sql("ALTER TABLE actions_members ADD FOREIGN KEY (boss_id) REFERENCES actions_members;
         ALTER TABLE actions_badges ADD FOREIGN KEY (member_id) REFERENCES actions_members");
    fails(member(map! { boss_id: 1000 }), "boss_id: does not exist");
    let (boss, holder) = (member(map! {}).unwrap(), member(map! {}).unwrap());
    member(map! { boss_id: boss["id"].clone() }).unwrap();
    let badge = |holder: &Record| {
        ash::create_input(Badge, map! { member_id: holder["id"].clone() }, ()).unwrap()
    };
    badge(&holder);
    for record in [&boss, &holder] {
        fails(ash::destroy(record, ()).map(|_| boss.clone()), "id: would leave records behind");
        let moved = ash::update_input(record, map! { id: 500 }, ());
        fails(moved, "id: would leave records behind");
        fails(ash::update_input(record, map! { boss_id: 1000 }, ()), "boss_id: does not exist");
    }
    // An update can change the key as well as a reference.
    let nobody = member(map! {}).unwrap();
    let missing = ash::update_input(&nobody, map! { id: 500, boss_id: 1000 }, ());
    fails(missing, "boss_id: does not exist");
    let left = ash::update_input(&boss, map! { id: 500, boss_id: holder["id"].clone() }, ());
    fails(left, "id: would leave records behind");
    let input = map! { id: "6b2f5a0e-93c3-4a6f-8a52-000000000001", member_id: 1000 };
    fails(ash::update_input(&badge(&holder), input, ()), "member_id: does not exist");
    let all = ash::bulk_destroy(Member, "destroy", (), all_at_once()).errors.unwrap();
    assert!(all[0].to_string().contains("would leave records behind"), "{all:?}");
    // PostgreSQL 18 has another code for this one.
    sql("ALTER TABLE actions_badges DROP CONSTRAINT actions_badges_member_id_fkey,
             ADD FOREIGN KEY (member_id) REFERENCES actions_members ON DELETE RESTRICT");
    let restricted = ash::destroy(&holder, ()).map(|_| boss.clone());
    fails(restricted, "id: would leave records behind");
}

#[test]
fn references_from_and_to_any_key() {
    needs_database!();
    resource! {
        pub Profile, domain: Blog, data_layer: Postgres;
        postgres { table "actions_profiles" }
        attributes {
            attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
            attribute :code, :string, public?: true
        }
        identities { identity :unique_code, [:code] }
        actions { defaults [:read, create: :*, update: :*] }
    }
    create_table(Profile);
    // The key is also a reference, whose constraint nobody has named.
    sql("CREATE TABLE actions_users (id bigint PRIMARY KEY);
         INSERT INTO actions_users VALUES (1), (2);
         ALTER TABLE actions_profiles ADD CONSTRAINT is_a_user FOREIGN KEY (id) REFERENCES actions_users;
         CREATE TABLE actions_aliases (code text REFERENCES actions_profiles (code))");
    let create = |id: i32, options: Opts| {
        ash::create_input(Profile, map! { id: id, code: format!("new {id}") }, options)
    };
    let missing = "violates the constraint `is_a_user`";
    assert_error(create(3, Opts::new()), missing);
    let first = create(1, Opts::new()).unwrap();
    assert_error(ash::update_input(&first, map! { id: 3 }, ()), missing);
    // Others can refer to any unique index.
    let left = "would leave records behind";
    ash::update_input(&first, map! { code: "old" }, ()).unwrap();
    sql("INSERT INTO actions_aliases VALUES ('old')");
    assert_error(ash::update_input(&first, map! { code: "x" }, ()), left);
    let mut options = Opts::new().upsert(true);
    options.upsert_fields = Some(UpsertFields::ReplaceAll);
    assert_error(create(1, options), left);
}

#[test]
fn deferred_constraints_are_errors_of_what_they_are_about() {
    needs_database!();
    resource! {
        pub Node, domain: Blog, data_layer: Postgres;
        postgres { table "actions_nodes" }
        attributes {
            integer_primary_key :id
            attribute :rank, :integer, public?: true
            attribute :parent_id, :integer, public?: true
        }
        relationships { belongs_to :parent, Node, define_attribute?: false }
        identities { identity :unique_rank, [:rank] }
        actions {
            defaults [:read, :destroy, create: :*, update: :*]
            create :hooked { accept :*  change after_action(|_, record, _| Ok(record)) }
        }
    }
    resource! {
        pub Leaf, domain: Blog, data_layer: Postgres;
        postgres { table "actions_leaves" }
        attributes { uuid_primary_key :id  attribute :node_id, :integer, public?: true }
        actions { defaults [:read, create: :*] }
    }
    create_table(Node);
    create_table(Leaf);
    sql("DROP INDEX actions_nodes_unique_rank_index;
         ALTER TABLE actions_nodes
             ADD UNIQUE (rank) DEFERRABLE INITIALLY DEFERRED,
             ADD FOREIGN KEY (parent_id) REFERENCES actions_nodes DEFERRABLE INITIALLY DEFERRED;
         ALTER TABLE actions_leaves
             ADD FOREIGN KEY (node_id) REFERENCES actions_nodes DEFERRABLE INITIALLY DEFERRED");
    let first = ash::create_input(Node, map! { rank: 1 }, ()).unwrap();
    ash::create_input(Leaf, map! { node_id: first["id"].clone() }, ()).unwrap();
    let orphan = || map! { parent_id: 1000 };
    for action in ["create", "hooked"] {
        let create = |input: Map| ash::create(Changeset::for_create(Node, action, input, ()), ());
        assert_error(create(orphan()), "parent_id: does not exist");
        assert_error(create(map! { rank: 1 }), "rank: has already been taken");
    }
    let created = ash::bulk_create([orphan()], Node, "create", all_at_once()).errors.unwrap();
    assert!(created[0].to_string().contains("parent_id: does not exist"), "{created:?}");
    assert_error(ash::destroy(&first, ()), "id: would leave records behind");
    // An update is sent on its own, so that its result comes before the constraint is checked.
    assert_error(ash::update_input(&first, orphan(), ()), "parent_id: does not exist");
    assert_eq!(ash::reload(&first, ()).unwrap()["parent_id"], Value::Nil);
    // The error of the `COMMIT` of several writes is about the right one of them.
    let result = transact(Node, || {
        ash::create_input(Leaf, map! { node_id: 1000 }, ())?;
        ash::create_input(Node, map! { rank: 1 }, ())
    });
    let error = result.unwrap_err().to_string();
    assert!(error.contains("rank: has already") || error.contains("actions_leaves"), "{error}");
    let result = transact(Node, || {
        ash::create_input(Node, map! { rank: 2 }, ())?;
        ash::destroy(&first, ()).map(|_| ())
    });
    assert_error(result, "id: would leave records behind");
    assert_eq!((values(Node, "rank"), values(Leaf, "id").len()), (vec![1.into()], 1));
    // The same constraint of the same table can be violated from both sides.
    let parent = ash::create_input(Node, map! { rank: 5 }, ()).unwrap();
    ash::create_input(Node, map! { parent_id: parent["id"].clone() }, ()).unwrap();
    let other = ash::create_input(Node, map! {}, ()).unwrap();
    for (parent_id, destroyed, text) in [
        (Value::Nil, &parent, "id: would leave records behind"),
        (1000.into(), &other, "parent_id: does not exist"),
    ] {
        let result = transact(Node, || {
            ash::create_input(Node, map! { parent_id: parent_id.clone() }, ())?;
            ash::destroy(destroyed, ()).map(|_| ())
        });
        assert_error(result, text);
    }
}

#[test]
fn names_of_constraints_that_are_too_long() {
    needs_database!();
    resource! {
        pub Wordy, domain: Blog, data_layer: Postgres;
        postgres { table "actions_a_table_whose_name_is_quite_long_but_still_allowed" }
        attributes {
            integer_primary_key :id
            attribute :organization_id, :integer, public?: true
            attribute :department_id, :integer, public?: true, constraints: [min: -5]
        }
        relationships {
            belongs_to :organization, Wordy, define_attribute?: false
            belongs_to :department, Wordy, define_attribute?: false
        }
        actions { defaults [:read, create: :*] }
    }
    create_table(Wordy);
    let table = "actions_a_table_whose_name_is_quite_long_but_still_allowed";
    // The first name is the one that AshPostgres gives it, and PostgreSQL chooses the others.
    sql(&format!(
        "ALTER TABLE {table}
             ADD CONSTRAINT {table}_organization_id_fkey
                 FOREIGN KEY (organization_id) REFERENCES {table},
             ADD FOREIGN KEY (department_id) REFERENCES {table},
             ADD CHECK (department_id > 0)"
    ));
    let create = |input: Map| ash::create_input(Wordy, input, ());
    assert_error(create(map! { organization_id: 9 }), "organization_id: does not exist");
    assert_error(create(map! { department_id: 9 }), "department_id: does not exist");
    assert_error(create(map! { department_id: -1 }), "department_id: is invalid");
}

#[test]
fn violations_in_other_tables_are_not_errors_of_the_input() {
    needs_database!();
    jobs!(Audited, "actions_audited");
    create_table(Audited);
    sql("CREATE TABLE actions_audit (name text NOT NULL, count bigint UNIQUE, job_id bigint);
         ALTER TABLE actions_audit ADD FOREIGN KEY (job_id) REFERENCES actions_audited;
         CREATE FUNCTION actions_audit() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
             IF TG_OP = 'DELETE' THEN
                 INSERT INTO actions_audit VALUES ('destroyed', NULL, -1);
                 RETURN OLD;
             END IF;
             INSERT INTO actions_audit VALUES (NULLIF(NEW.name, 'no name'), NEW.count);
             RETURN NEW;
         END $$;
         CREATE TRIGGER t AFTER INSERT OR DELETE ON actions_audited
         FOR EACH ROW EXECUTE FUNCTION actions_audit()");
    let create =
        |name: &str, count: i32| ash::create_input(Audited, map! { name: name, count: count }, ());
    let first = create("a", 1).unwrap();
    for (result, text) in [
        (create("no name", 2), "null value in column \"name\" of relation \"actions_audit\""),
        (create("b", 1), "\"actions_audit_count_key\""),
        (ash::destroy(&first, ()).map(|_| first.clone()), "\"actions_audit_job_id_fkey\""),
    ] {
        assert_eq!(assert_error(result, text).class(), ErrorClass::Unknown);
    }
    // The other table can have the same name in another schema.
    let schema: String = client().query_one("SELECT current_schema()", &[]).unwrap().get(0);
    sql(&format!(
        "CREATE SCHEMA {schema}_audit;
         CREATE TABLE {schema}_audit.actions_audited (id bigint PRIMARY KEY, name text NOT NULL);
         CREATE OR REPLACE FUNCTION actions_audit() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
             INSERT INTO {schema}_audit.actions_audited VALUES (1, NULLIF(NEW.name, 'no name'));
             RETURN NEW;
         END $$"
    ));
    for (result, text) in [
        (create("no name", 2), "null value in column \"name\" of relation \"actions_audited\""),
        (create("c", 2).and_then(|_| create("d", 2)), "\"actions_audited_pkey\""),
    ] {
        assert_eq!(assert_error(result, text).class(), ErrorClass::Unknown);
    }
    // A violation of the table itself still is one, and so is what a trigger says about it.
    assert_error(create("a", 3), "name: has already been taken");
    sql("CREATE OR REPLACE FUNCTION actions_audit() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
             RAISE check_violation USING CONSTRAINT = 'actions_audited_count_check';
         END $$");
    assert_error(create("e", -1), "count: is invalid");
    assert_eq!(values(Audited, "name"), ["a".into(), "c".into()]);
}

#[test]
fn messages_do_not_contain_stored_values() {
    needs_database!();
    jobs!(Secret, "actions_secret");
    create_table(Secret);
    sql("ALTER TABLE actions_secret ALTER COLUMN count TYPE text;
         INSERT INTO actions_secret (name, count) VALUES ('a', 'PIN-1234')");
    for error in [
        ash::read(Secret, ()).unwrap_err(),
        transact(Secret, || ash::read(Secret, ())).unwrap_err(),
        ash::bulk_update(Secret, "update", map! { name: "b" }, all_at_once())
            .errors
            .unwrap()
            .remove(0),
    ] {
        assert!(error.to_string().contains("not valid for its type (SQLSTATE 22P02)"), "{error}");
        assert!(!format!("{error} {error:?}").contains("PIN"), "{error:?}");
        let original = error.find_source::<postgres::Error>().unwrap();
        assert!(original.as_db_error().unwrap().message().contains("PIN-1234"));
    }
}
